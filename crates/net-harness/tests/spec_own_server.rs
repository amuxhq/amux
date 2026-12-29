//! A person's own server from the first press to the last: turned on from
//! their phone, given a task before it is ready, changed, and turned off.

use std::time::{Duration, Instant};

use prost::Message as _;
use provider_fakes::script::Step;
use sandbox_core::provider::{From, Machine, MachineName, Power, Size};
use sandbox_fakes::pretend_server::{PretendServer, Sudo};
use support::*;
use vm_core::Amounts;
use wire::sandbox_server::Standing;
use wire::{
    ChangeSandboxServerRequest, MachinesPreparing, RootAccess, SandboxServer, SandboxTrouble,
    SetUpSandboxServerRequest, SetUpServerOutcome, TurnOffSandboxServerRequest,
};

use crate::spec_sandboxes::{AMOUNTS, OPENED, PHONE, SERVER, World, until_said};
use crate::support;

type HostService = wire::host_service_client::HostServiceClient<client::Conn>;

fn halfway() -> Option<MachinesPreparing> {
    Some(MachinesPreparing {
        downloaded_percent: Some(40),
        problem: String::new(),
    })
}

/// The server's amux, as the phone asks it.
async fn there(world: &World) -> HostService {
    let person = world.net.person(PHONE).await.unwrap();
    let server = host_id(&world.net, SERVER);
    let to = person.carried_to(server.as_bytes()).unwrap();
    let origin = to.origin();
    HostService::with_origin(to, origin)
}

async fn set_up(world: &World, password: Option<&str>) -> SetUpServerOutcome {
    let asked = SetUpSandboxServerRequest {
        memory_gb: 40,
        disk_gb: 150,
        password: password.map(str::to_owned),
    };
    let answer = there(world).await.set_up_sandbox_server(asked).await;
    answer.unwrap().into_inner().outcome()
}

/// Waits until the phone reads of the server what `is` takes.
async fn reads(world: &World, what: &str, is: impl Fn(&Standing) -> bool) {
    let server = host_id(&world.net, SERVER);
    let phone = world.net.runtime(PHONE).unwrap();
    let read = world.until(what, || async {
        let said: Option<SandboxServer> = phone
            .host_entry_of(server)
            .and_then(|entry| entry.sandbox_server);
        let standing = said.as_ref().and_then(|said| said.standing.as_ref());
        standing
            .is_some_and(&is)
            .then_some(())
            .ok_or_else(|| format!("{said:?}"))
    });
    read.await.unwrap();
}

/// Says on the phone that the server is theirs, as the app does with setting
/// it up, and waits until sandboxes can run there.
async fn is_theirs(world: &World) {
    let server = host_id(&world.net, SERVER);
    let phone = world.net.runtime(PHONE).unwrap();
    phone.say_yours(server, true).unwrap();
    let listed = world.until("the server to be a place for sandboxes", || async {
        let name = format!("sandbox-provider/{server}");
        let listed = phone.shared().read(|list| {
            let held = list.get(&name)?;
            wire::SharedSandboxProvider::decode(held).ok()
        });
        listed.map(|held| held.label).ok_or("not yet")
    });
    assert_eq!(listed.await.unwrap(), SERVER);
}

/// Starts the task, and waits until the phone says that it waits for the
/// server.
async fn starts_a_task_that_waits(world: &World) {
    let mut service = world.service(PHONE).await;
    let asked = wire::SubscribeSandboxesRequest {};
    let mut said = service
        .subscribe_sandboxes(asked)
        .await
        .unwrap()
        .into_inner();
    world.start(PHONE).await;
    until_said(&mut said, "that it waits for the server", |said| {
        let mut all = said.sandboxes.iter();
        let one = all.find(|one| one.sandbox_id == world.sandbox.as_bytes())?;
        (one.trouble() == SandboxTrouble::ServerGettingReady).then_some(())
    })
    .await;
    assert_eq!(world.machines().await, []);
}

/// The person has a password for `sudo`. It is typed once, and wrongly the
/// first time; nothing later asks for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_is_turned_on_used_changed_and_turned_off_from_a_phone() {
    let server = PretendServer::new();
    server.host().prepares(halfway());
    let steps = vec![text(OPENED), Step::TurnEnd];
    let world = World::beside(&server, steps).await;
    reads(
        &world,
        "that it can hold them",
        |said| matches!(said, Standing::Offered(at) if at.root() == RootAccess::Password),
    )
    .await;

    let wrong = set_up(&world, Some("sesame")).await;
    assert_eq!(wrong, SetUpServerOutcome::WrongPassword);
    let right = set_up(&world, Some("open sesame")).await;
    assert_eq!(right, SetUpServerOutcome::Started);
    is_theirs(&world).await;
    reads(
        &world,
        "how far it is",
        |said| matches!(said, Standing::Held(held) if held.downloaded_percent == Some(40)),
    )
    .await;
    starts_a_task_that_waits(&world).await;

    server.host().prepares(None);
    world.until_says(PHONE, OPENED).await;

    let more = ChangeSandboxServerRequest {
        memory_gb: 48,
        disk_gb: 200,
    };
    there(&world)
        .await
        .change_sandbox_server(more)
        .await
        .unwrap();
    reads(
        &world,
        "the new amounts",
        |said| matches!(said, Standing::Held(held) if (held.memory_gb, held.disk_gb) == (48, 200)),
    )
    .await;
    let machines = world.machines().await;
    assert_eq!(machines[0].power, Power::Running, "it isn't put to sleep");

    let off = TurnOffSandboxServerRequest {};
    there(&world)
        .await
        .turn_off_sandbox_server(off)
        .await
        .unwrap();
    world.until_nowhere().await;
    reads(&world, "that it can be turned on again", |said| {
        matches!(said, Standing::Offered(_))
    })
    .await;
    let asked = server.asked();
    assert_eq!(asked.lines().count(), 3, "found out, wrong and right");
    assert!(!asked.contains("sesame"), "{asked}");
    world.end().await;
}

/// The person can't become root there, so somebody who can runs the command
/// they are given. The first task waits all the same, and only that
/// administrator changes anything later.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_an_administrator_turns_on_is_used_from_a_phone() {
    for sudo in [Sudo::DoesNotKnow, Sudo::Missing] {
        let server = PretendServer::new();
        server.is_by_administrator(true);
        server.host().prepares(halfway());
        let steps = vec![text(OPENED), Step::TurnEnd];
        let world = World::beside(&server, steps).await;
        reads(&world, "that it can hold them", |said| {
            matches!(said, Standing::Offered(_))
        })
        .await;
        server.sudo(sudo);
        let refused = set_up(&world, Some("open sesame")).await;
        assert_eq!(refused, SetUpServerOutcome::NotAllowed, "{sudo:?}");
        reads(
            &world,
            "that it takes an administrator",
            |said| matches!(said, Standing::Offered(at) if at.root() == RootAccess::Administrator),
        )
        .await;

        server.turn_on(AMOUNTS);
        is_theirs(&world).await;
        starts_a_task_that_waits(&world).await;
        server.host().prepares(None);
        world.until_says(PHONE, OPENED).await;

        let off = TurnOffSandboxServerRequest {};
        let refused = there(&world).await.turn_off_sandbox_server(off).await;
        let refused = refused.unwrap_err();
        assert!(refused.message().contains("administrator"), "{refused}");
        assert_eq!(world.machines().await.len(), 1);
        world.end().await;
    }
}

/// Where `sudo` asks for nothing, nothing is typed.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_sudo_is_free_is_turned_on_with_one_press() {
    let server = PretendServer::new();
    server.sudo(Sudo::Free);
    let steps = vec![text(OPENED), Step::TurnEnd];
    let world = World::beside(&server, steps).await;
    reads(
        &world,
        "that sudo is free",
        |said| matches!(said, Standing::Offered(at) if at.root() == RootAccess::Free),
    )
    .await;
    assert_eq!(set_up(&world, None).await, SetUpServerOutcome::Started);
    is_theirs(&world).await;
    let asked = std::time::Instant::now();
    world.start(PHONE).await;
    world.until_says(PHONE, OPENED).await;
    assert!(asked.elapsed() < Duration::from_secs(30));
    world.end().await;
}

const ADDED: &str = "They add up now.";

/// A sandbox of the phone's in the middle of a turn, and another beside it,
/// with room for both but not for all they could grow to.
struct AtWork {
    server: PretendServer,
    world: World,
    its: Machine,
    other: Machine,
}

impl AtWork {
    async fn new() -> Self {
        let server = PretendServer::new();
        let go = Step::WaitFor { path: "go".into() };
        let steps = vec![text(OPENED), go, text(ADDED), Step::TurnEnd];
        let world = World::beside(&server, steps).await;
        server.turn_on(Amounts {
            memory_gb: 15,
            disk_gb: 150,
        });
        is_theirs(&world).await;
        world.start(PHONE).await;
        world.until_says(PHONE, OPENED).await;
        let its = world.machines().await.remove(0);
        let other = MachineName::new("other", &[9; 16], 1);
        let size = Size {
            cpus: 2,
            memory_gb: 8,
        };
        let machines = server.machines();
        let other = machines.create(&other, &From::Base, size).await.unwrap();
        let at_work = Self {
            server,
            world,
            its,
            other,
        };
        at_work.becomes(&at_work.other, Power::Running).await;
        // From here on neither counts as only just started.
        at_work.server.start();
        at_work.becomes(&at_work.other, Power::Running).await;
        at_work
    }

    /// Both outgrow what they may have, the phone's faster.
    fn grow(&self) {
        let host = self.server.host();
        host.has_memory(&self.other.name.0, 7 << 10, 50);
        host.has_memory(&self.its.name.0, (7 << 10) + 100, 100);
    }

    async fn power(&self, machine: &Machine) -> Power {
        let all = self.server.machines().list().await.unwrap();
        all.machine(&machine.name).unwrap().power
    }

    async fn becomes(&self, machine: &Machine, wanted: Power) {
        let became = self.world.until("it to stand so", || async {
            let power = self.power(machine).await;
            (power == wanted)
                .then_some(())
                .ok_or(format!("{power:?} and not {wanted:?}"))
        });
        became.await.unwrap();
    }
}

/// Two sandboxes at work outgrow what they may have. The one that grows faster
/// is stopped in the middle of its turn, which the phone says at once, and its
/// agent carries on where it was once the other sleeps.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_stopped_for_want_of_memory_carries_on_by_itself() {
    let at_work = AtWork::new().await;
    let AtWork {
        server,
        world,
        its,
        other,
    } = &at_work;
    let mut said = world.sandboxes(PHONE).await;
    at_work.grow();
    at_work.becomes(its, Power::Paused).await;
    let stopped = Instant::now();
    until_said(&mut said, "that it is stopped", |said| {
        let mut all = said.sandboxes.iter();
        all.any(|one| one.trouble() == SandboxTrouble::Paused)
            .then_some(())
    })
    .await;
    // Long before its link would be given up.
    let after = stopped.elapsed();
    assert!(after < Duration::from_secs(5), "{after:?}");

    server.machines().stop(&other.id).await.unwrap();
    at_work.becomes(other, Power::Asleep).await;
    // A minute after it was stopped.
    let paused = server.root().join("store/machines").join(&its.name.0);
    let paused = std::fs::File::options()
        .write(true)
        .open(paused.join("paused"))
        .unwrap();
    let before = std::time::SystemTime::now() - Duration::from_secs(61);
    paused.set_modified(before).unwrap();
    at_work.becomes(its, Power::Running).await;
    world.net.open_gate("go").unwrap();
    world.until_says(PHONE, ADDED).await;
    at_work.world.end().await;
}

/// The phone has the chat open, and nothing more. Its sandbox grows faster and
/// is left alone all the same, and sleeps once its turn is over.
#[tokio::test(flavor = "multi_thread")]
async fn the_chat_somebody_looks_at_is_not_stopped_and_may_sleep() {
    let at_work = AtWork::new().await;
    let AtWork {
        world, its, other, ..
    } = &at_work;
    let mut chat = world.observe(PHONE).await;
    // Until the server has heard of it.
    tokio::time::sleep(Duration::from_secs(1)).await;
    at_work.grow();
    at_work.becomes(other, Power::Paused).await;
    assert_eq!(at_work.power(its).await, Power::Running);
    world.net.open_gate("go").unwrap();
    chat.observe_until(|events| says(events, ADDED), Duration::from_secs(30))
        .await
        .unwrap();
    at_work.becomes(its, Power::Asleep).await;
    drop(chat);
    at_work.world.end().await;
}
