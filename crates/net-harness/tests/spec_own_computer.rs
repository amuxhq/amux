//! A person's own computer from the first press to the last: turned on in
//! front of it or from their phone, given a task before it is ready, changed,
//! and turned off.

use std::time::{Duration, Instant};

use prost::Message as _;
use provider_fakes::script::Step;
use sandbox_core::provider::{From, Machine, MachineName, Power, Size};
use sandbox_fakes::pretend_computer::{PretendComputer, Sudo};
use support::*;
use vm_core::Amounts;
use wire::sandboxes_on_host::Standing;
use wire::{
    ChangeSandboxesRequest, MachinesPreparing, RootAccess, RootAnswer, SandboxTrouble,
    SandboxesOnHost, SetUpSandboxesRequest, TurnOffSandboxesRequest,
};

use crate::spec_sandboxes::{AMOUNTS, COMPUTER, IN_SHOP, OPENED, PHONE, World, until_said};
use crate::support;

type HostService = wire::host_service_client::HostServiceClient<client::Conn>;

fn halfway() -> Option<MachinesPreparing> {
    Some(MachinesPreparing {
        downloaded_percent: Some(40),
        problem: String::new(),
    })
}

/// The computer's amux, as the phone asks it.
async fn there(world: &World) -> HostService {
    let person = world.net.person(PHONE).await.unwrap();
    let computer = host_id(&world.net, COMPUTER);
    let to = person.carried_to(computer.as_bytes()).unwrap();
    let origin = to.origin();
    HostService::with_origin(to, origin)
}

async fn set_up(world: &World, password: Option<&str>) -> RootAnswer {
    let asked = SetUpSandboxesRequest {
        memory_gb: 40,
        disk_gb: 150,
        password: password.map(str::to_owned),
    };
    let answer = there(world).await.set_up_sandboxes(asked).await;
    answer.unwrap().into_inner().outcome()
}

/// Waits until the phone reads of the computer what `is` takes.
async fn reads(world: &World, what: &str, is: impl Fn(&Standing) -> bool) {
    let computer = host_id(&world.net, COMPUTER);
    let phone = world.net.runtime(PHONE).unwrap();
    let read = world.until(what, || async {
        let said: Option<SandboxesOnHost> = phone
            .host_entry_of(computer)
            .and_then(|entry| entry.sandboxes);
        let standing = said.as_ref().and_then(|said| said.standing.as_ref());
        standing
            .is_some_and(&is)
            .then_some(())
            .ok_or_else(|| format!("{said:?}"))
    });
    read.await.unwrap();
}

/// Says on the phone that the computer is theirs, as the app does with setting
/// it up, and waits until sandboxes can run there.
async fn is_theirs(world: &World) {
    let computer = host_id(&world.net, COMPUTER);
    let phone = world.net.runtime(PHONE).unwrap();
    phone.say_yours(computer, true).unwrap();
    is_a_place(world, PHONE).await;
}

/// Waits until `device` knows the computer as a place for sandboxes.
async fn is_a_place(world: &World, device: &str) {
    let computer = host_id(&world.net, COMPUTER);
    let device = world.net.runtime(device).unwrap();
    let listed = world.until("the computer to be a place for sandboxes", || async {
        let name = format!("sandbox-provider/{computer}");
        let listed = device
            .shared()
            .read(|list| wire::SharedSandboxProvider::decode(list.get(&name)?).ok());
        listed.map(|held| held.kind()).ok_or("not yet")
    });
    assert_eq!(listed.await.unwrap(), wire::SandboxProviderKind::Device);
}

/// Starts the task, and waits until the phone says that it waits for the
/// computer.
async fn starts_a_task_that_waits(world: &World) {
    let mut service = world.service(PHONE).await;
    let asked = wire::SubscribeSandboxesRequest {};
    let mut said = service
        .subscribe_sandboxes(asked)
        .await
        .unwrap()
        .into_inner();
    world.start(PHONE).await;
    until_said(&mut said, "that it waits for the computer", |said| {
        let mut all = said.sandboxes.iter();
        let one = all.find(|one| one.sandbox_id == world.sandbox.as_bytes())?;
        (one.trouble() == SandboxTrouble::DeviceGettingReady).then_some(())
    })
    .await;
    assert_eq!(world.machines().await, []);
}

/// The person has a password for `sudo`. It is typed once, and wrongly the
/// first time; nothing later asks for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_is_turned_on_used_changed_and_turned_off_from_a_phone() {
    let computer = PretendComputer::new();
    computer.host().prepares(halfway());
    let steps = vec![text(OPENED), Step::TurnEnd];
    let world = World::beside(&computer, steps).await;
    reads(
        &world,
        "that it can hold them",
        |said| matches!(said, Standing::Offered(at) if at.root() == RootAccess::Password),
    )
    .await;

    let wrong = set_up(&world, Some("sesame")).await;
    assert_eq!(wrong, RootAnswer::WrongPassword);
    let right = set_up(&world, Some("open sesame")).await;
    assert_eq!(right, RootAnswer::Started);
    is_theirs(&world).await;
    reads(
        &world,
        "how far it is",
        |said| matches!(said, Standing::Held(held) if held.downloaded_percent == Some(40)),
    )
    .await;
    starts_a_task_that_waits(&world).await;

    computer.host().prepares(None);
    world.until_says(PHONE, OPENED).await;

    let more = ChangeSandboxesRequest {
        memory_gb: 48,
        disk_gb: 200,
    };
    there(&world).await.change_sandboxes(more).await.unwrap();
    reads(
        &world,
        "the new amounts",
        |said| matches!(said, Standing::Held(held) if (held.memory_gb, held.disk_gb) == (48, 200)),
    )
    .await;
    let machines = world.machines().await;
    assert_eq!(machines[0].power, Power::Running, "it isn't put to sleep");

    let off = TurnOffSandboxesRequest {};
    there(&world).await.turn_off_sandboxes(off).await.unwrap();
    world.until_nowhere().await;
    reads(&world, "that it can be turned on again", |said| {
        matches!(said, Standing::Offered(_))
    })
    .await;
    let asked = computer.asked();
    assert_eq!(asked.lines().count(), 3, "found out, wrong and right");
    assert!(!asked.contains("sesame"), "{asked}");
    world.end().await;
}

/// The person can't become root there, so somebody who can runs the command
/// they are given. The first task waits all the same, and only that
/// administrator changes anything later.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_an_administrator_turns_on_is_used_from_a_phone() {
    for sudo in [Sudo::DoesNotKnow, Sudo::Missing] {
        let computer = PretendComputer::new();
        computer.is_by_administrator(true);
        computer.host().prepares(halfway());
        let steps = vec![text(OPENED), Step::TurnEnd];
        let world = World::beside(&computer, steps).await;
        reads(&world, "that it can hold them", |said| {
            matches!(said, Standing::Offered(_))
        })
        .await;
        computer.sudo(sudo);
        let refused = set_up(&world, Some("open sesame")).await;
        assert_eq!(refused, RootAnswer::NotAllowed, "{sudo:?}");
        reads(
            &world,
            "that it takes an administrator",
            |said| matches!(said, Standing::Offered(at) if at.root() == RootAccess::Administrator),
        )
        .await;

        computer.turn_on(AMOUNTS);
        is_theirs(&world).await;
        starts_a_task_that_waits(&world).await;
        computer.host().prepares(None);
        world.until_says(PHONE, OPENED).await;

        let off = TurnOffSandboxesRequest {};
        let refused = there(&world).await.turn_off_sandboxes(off).await;
        let refused = refused.unwrap_err();
        assert!(refused.message().contains("administrator"), "{refused}");
        assert_eq!(world.machines().await.len(), 1);
        world.end().await;
    }
}

/// Where `sudo` asks for nothing, nothing is typed.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_whose_sudo_is_free_is_turned_on_with_one_press() {
    let computer = PretendComputer::new();
    computer.sudo(Sudo::Free);
    let steps = vec![text(OPENED), Step::TurnEnd];
    let world = World::beside(&computer, steps).await;
    reads(
        &world,
        "that sudo is free",
        |said| matches!(said, Standing::Offered(at) if at.root() == RootAccess::Free),
    )
    .await;
    assert_eq!(set_up(&world, None).await, RootAnswer::Started);
    is_theirs(&world).await;
    let asked = std::time::Instant::now();
    world.start(PHONE).await;
    world.until_says(PHONE, OPENED).await;
    assert!(asked.elapsed() < Duration::from_secs(30));
    world.end().await;
}

/// The computer in front is turned on by its own amux, and nobody is asked
/// whether it is theirs. Its sandbox works on with that amux closed, and the
/// phone has what it did once it is said to be the same person's.
#[tokio::test(flavor = "multi_thread")]
async fn the_computer_in_front_is_turned_on_and_its_sandbox_goes_on_with_amux_closed() {
    let computer = PretendComputer::new();
    computer.sudo(Sudo::Free);
    let steps = vec![
        text("The paint has to dry."),
        Step::Pause { ms: 3_000 },
        Step::Spawn {
            command: "touch \"$HOME/dry\"".to_owned(),
        },
        text(OPENED),
        Step::TurnEnd,
    ];
    let mut world = World::beside(&computer, steps).await;
    let here = world.net.person(COMPUTER).await.unwrap().node();
    let origin = here.origin();
    let mut here = HostService::with_origin(here, origin);
    let asked = SetUpSandboxesRequest {
        memory_gb: 16,
        disk_gb: 100,
        password: None,
    };
    let answer = here.set_up_sandboxes(asked).await.unwrap();
    assert_eq!(answer.into_inner().outcome(), RootAnswer::Started);

    is_a_place(&world, COMPUTER).await;
    world.start(COMPUTER).await;
    world.until_says(COMPUTER, "The paint has to dry.").await;
    world.net.stop_daemon(COMPUTER).await.unwrap();
    let dry = world.until("the agent to go on", || async {
        let seen = world.on_machine("ls \"$HOME\"").await;
        seen.contains("dry").then_some(()).ok_or(seen)
    });
    dry.await.unwrap();
    world.net.restart_daemon(COMPUTER).await.unwrap();
    let phone = host_id(&world.net, PHONE);
    let answered = world.net.runtime(COMPUTER).unwrap().say_yours(phone, true);
    answered.unwrap();
    is_theirs(&world).await;
    world.until_says(PHONE, OPENED).await;
}

/// Two sandboxes at work outgrow what they may have. The one that grows faster
/// is stopped in the middle of its turn, which the phone says, and its agent
/// carries on where it was once the other sleeps.
/// A sandbox on the person's own computer, in the middle of a turn that takes
/// some seconds more.
async fn at_work(computer: &PretendComputer) -> World {
    let long = vec![
        text("The paint has to dry."),
        Step::Pause { ms: 4_000 },
        text(OPENED),
        Step::TurnEnd,
    ];
    let world = World::beside(computer, long).await;
    computer.turn_on(AMOUNTS);
    is_theirs(&world).await;
    let mut door = world.net.front_door(COMPUTER).await.unwrap();
    let asked = wire::UpdateSettingsRequest {
        keep_awake: Some(true),
        ..Default::default()
    };
    door.update_settings(asked).await.unwrap();
    assert!(!world.net.keeps_awake(COMPUTER).unwrap());
    world.start(PHONE).await;
    world.until_says(COMPUTER, "The paint has to dry.").await;
    world
}

/// Nobody notices an update: the sandbox runs on without amux, and its agent
/// ends its turn.
#[tokio::test(flavor = "multi_thread")]
async fn an_update_of_amux_leaves_its_sandboxes_running() {
    let computer = PretendComputer::new();
    let mut world = at_work(&computer).await;
    let awake = world.until("the computer to be kept awake", || async {
        world
            .net
            .keeps_awake(COMPUTER)
            .unwrap()
            .then_some(())
            .ok_or("no")
    });
    awake.await.unwrap();
    let before = world.on_machine("echo $AMUX_TEST_BOOT_ID").await;
    world.net.update_daemon(COMPUTER).await.unwrap();
    assert_eq!(world.machines().await[0].power, Power::Running);
    let after = world.on_machine("echo $AMUX_TEST_BOOT_ID").await;
    assert_eq!(before, after);
    world.until_says(PHONE, OPENED).await;
    world.until_power(Power::Asleep).await;
    assert!(!world.net.keeps_awake(COMPUTER).unwrap());
    world.end().await;
}

/// Somebody stops amux there: by the time it is gone its sandboxes are asleep,
/// whatever they were at. Started again, it has the one at work go on.
#[tokio::test(flavor = "multi_thread")]
async fn stopping_amux_puts_its_sandboxes_to_sleep_first() {
    let computer = PretendComputer::new();
    let mut world = at_work(&computer).await;
    world.net.stop_daemon(COMPUTER).await.unwrap();
    assert_eq!(world.machines().await[0].power, Power::Asleep);
    world.net.restart_daemon(COMPUTER).await.unwrap();
    world.until_says(PHONE, OPENED).await;
    world.end().await;
}

/// `amux uninstall --delete-data` there. It says which sandbox has work that is
/// nowhere else, though that one sleeps, and has none of them left before amux
/// goes: no machine, no file, no service, and no chat on the person's phone.
#[tokio::test(flavor = "multi_thread")]
async fn uninstalling_amux_says_what_its_sandboxes_hold_and_leaves_nothing_of_them() {
    let computer = PretendComputer::new();
    let steps = vec![text(OPENED), Step::TurnEnd];
    let world = World::beside(&computer, steps).await;
    computer.turn_on(AMOUNTS);
    is_theirs(&world).await;
    world.start(PHONE).await;
    world.until_says(COMPUTER, OPENED).await;
    let work = format!("{IN_SHOP} && echo 12.40 > till.txt");
    world.on_machine(&work).await;
    world.until_power(Power::Asleep).await;

    let person = world.net.person(COMPUTER).await.unwrap();
    let me = host_id(&world.net, COMPUTER);
    let going = person.sandboxes().would_lose(me.as_bytes()).await.unwrap();
    let mut inventory = world.net.observe_inventory(COMPUTER).await.unwrap();
    let agents = |events: &[wire::InventoryEvent]| net_harness::observe::inventory_agents(events);
    let has_it = |events: &[wire::InventoryEvent]| !agents(events).is_empty();
    let events = inventory
        .observe_until(has_it, net_harness::PATIENCE)
        .await
        .unwrap();
    let agents = agents(events);
    assert_eq!(
        app_core::sandboxes::once::go_with_amux(false, &going, &agents),
        [
            "This computer has 1 sandbox. It and its chats go too.",
            "Work in it isn’t pushed: open-the-shop.",
        ]
    );
    let here = person.host(me.as_bytes());
    here.turn_off_sandboxes().await.unwrap();
    world.until_nowhere().await;
    assert!(!computer.holds_any(), "its service");
    assert_eq!(std::fs::read_dir(computer.root()).unwrap().count(), 0);
    world.end().await;
}

const ADDED: &str = "They add up now.";

/// A sandbox of the phone's in the middle of a turn, and another beside it,
/// with room for both but not for all they could grow to.
struct AtWork {
    computer: PretendComputer,
    world: World,
    its: Machine,
    other: Machine,
}

impl AtWork {
    async fn new() -> Self {
        let computer = PretendComputer::new();
        let go = Step::WaitFor { path: "go".into() };
        let steps = vec![text(OPENED), go, text(ADDED), Step::TurnEnd];
        let world = World::beside(&computer, steps).await;
        computer.turn_on(Amounts {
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
        let machines = computer.machines();
        let other = machines
            .create(&other, &From::Base, size, "")
            .await
            .unwrap();
        let at_work = Self {
            computer,
            world,
            its,
            other,
        };
        at_work.becomes(&at_work.other, Power::Running).await;
        // From here on neither counts as only just started.
        at_work.computer.start();
        at_work.becomes(&at_work.other, Power::Running).await;
        at_work
    }

    /// Both outgrow what they may have, the phone's faster.
    fn grow(&self) {
        let host = self.computer.host();
        host.has_memory(&self.other.name.0, 7 << 10, 50);
        host.has_memory(&self.its.name.0, (7 << 10) + 100, 100);
    }

    async fn power(&self, machine: &Machine) -> Power {
        let all = self.computer.machines().list().await.unwrap();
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
        computer,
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

    computer.machines().stop(&other.id).await.unwrap();
    at_work.becomes(other, Power::Asleep).await;
    // A minute after it was stopped.
    let paused = computer.root().join("store/machines").join(&its.name.0);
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
    // Until the computer has heard of it.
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
