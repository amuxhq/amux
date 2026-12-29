//! Real machines on the computer the stories run on, told with nobody signed
//! in: how long one takes to start and to wake, and what becomes of eight that
//! build at once. What was seen is left in the file `times` names
//! (docs/MAC_SANDBOXES.md).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use net_harness::until_within;
use provider_fakes::script::Step;
use sandbox_core::provider::{Machine, Power};
use sandbox_fakes::own_computer;
use support::ground::{Ground, OnReal, Real};
use support::*;
use uuid::Uuid;
use wire::{ListMachinesRequest, MachinePower};

use crate::spec_sandboxes::{World, plays};
use crate::support;

const DESK: &str = "desk";
/// What the story of eight waits for: a build with too little memory for all
/// of them takes as long as it takes.
const BUILDS_WITHIN: Duration = Duration::from_secs(30 * 60);

fn notes(world: &World) -> Arc<OnReal> {
    match &world.ground {
        Ground::Real(real) => real.clone(),
        _ => unreachable!("these are told on real machines"),
    }
}

/// A sandbox of its own for the next chat of the world's.
fn another(world: &mut World) -> (Uuid, Uuid) {
    (world.sandbox, world.agent) = (Uuid::new_v4(), Uuid::new_v4());
    (world.sandbox, world.agent)
}

/// Has the first sandbox done with, and waits for the copy that later ones
/// start from.
async fn has_a_copy(world: &World) {
    let asked = Instant::now();
    world.start(DESK).await;
    world.until_says(DESK, "Reply 1.").await;
    world.ground.took("the first, from the image", asked);
    let copied = world.until("a copy to be made", || async {
        let all = world.ground.provider().list().await.unwrap();
        // The machine it was made on goes once that is done.
        (all.copies.len() == 1 && all.machines.len() == 1)
            .then_some(())
            .ok_or(format!("{all:?}"))
    });
    copied.await.unwrap();
    world.ground.took("until it is there", asked);
}

/// Leaves a saved disk with amux, the shop and a pretend agent on it, to turn
/// sandboxes on with as their image.
#[tokio::test(flavor = "multi_thread")]
async fn an_image_with_pretend_agents_is_made() {
    let real = Real::asked_for().unwrap();
    let machines = OnReal::new(&real, plays(builds()), Duration::ZERO, false);
    machines.stocked("stocked").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ten_start_from_the_copy_and_wake_from_sleep() {
    let mut world = World::on_this_computer(builds()).await;
    has_a_copy(&world).await;
    let mut all = Vec::new();
    for count in 1..=10 {
        all.push(another(&mut world));
        let asked = Instant::now();
        world.start(DESK).await;
        world.until_says(DESK, "Reply 1.").await;
        world.ground.took(&format!("start {count}"), asked);
    }
    for (count, (sandbox, agent)) in (1..).zip(all) {
        (world.sandbox, world.agent) = (sandbox, agent);
        world
            .until("it to be asleep", || async {
                let all = world.machines().await;
                let its = all
                    .iter()
                    .find(|one| one.name.sandbox() == Some(*sandbox.as_bytes()));
                match its {
                    Some(one) if one.power == Power::Asleep => Ok(()),
                    other => Err(format!("{other:?}")),
                }
            })
            .await
            .unwrap();
        let asked = Instant::now();
        world.send(DESK, "Again.").await.unwrap();
        world.until_says(DESK, "Built 1.").await;
        world.ground.took(&format!("wake {count}"), asked);
    }
    world.end().await;
}

/// A build of six files, two at a time, each of which has its compiler take
/// a gigabyte and a half, and then a linker. It says how it ended, and
/// what the program it made says.
const BUILD: &str = r##"
while test -e /opt/waits; do sleep 1; done
if ! test -e /opt/builds; then echo > /root/result-N; exit; fi
exec > /root/build-N.log 2>&1
rm -rf /root/build && mkdir -p /root/build && cd /root/build
python3 - <<'MAKE'
for at in range(6):
    with open(f"part{at}.cc", "w") as file:
        for name in ["map", "string", "vector", "functional"]:
            print(f"#include <{name}>", file=file)
        for n in range(120):
            print(f"""struct S{n} {{ int a; std::map<int, S{n}*> in; }};
__attribute__((noinline)) static long f{n}() {{
  std::map<int, S{n}> m; std::vector<S{n}> v; m[{n}].a = {at}; long all = 0;
  for (auto& [k, s] : m) {{ v.push_back(s); all += k + s.a; }}
  std::function<long(int)> g = [&](int x) {{ return all + x + (long)v.size(); }};
  return g({n}); }}""", file=file)
        table = ", ".join(f"f{n}" for n in range(120))
        print(f"long (*const all{at}[])() = {{ {table} }};", file=file)
        print(f"long sum{at}() {{ long sum = 0; for (auto f : all{at}) sum += f(); return sum; }}", file=file)
with open("main.cc", "w") as file:
    print("#include <cstdio>", file=file)
    for at in range(6):
        print(f"long sum{at}();", file=file)
    sums = " + ".join(f"sum{at}()" for at in range(6))
    print(f"int main() {{ std::printf(\"%ld\", {sums}); }}", file=file)
MAKE
seq 0 5 | xargs -P2 -I% g++ -g -O1 -c part%.cc && g++ -g -o built main.cc part*.o && ./built > said
echo "$? $(cat said)" > /root/result-N.new
mv /root/result-N.new /root/result-N
"##;

/// What the chats play: a word, and then a build for each message, whose end
/// they wait for as an agent does.
fn builds() -> Vec<Step> {
    let mut steps = vec![text("Reply 1."), Step::TurnEnd];
    for nth in 1..=3 {
        steps.extend([
            Step::Spawn {
                command: BUILD.replace('N', &nth.to_string()),
            },
            Step::WaitFor {
                path: format!("/root/result-{nth}").into(),
            },
            text(&format!("Built {nth}.")),
            Step::TurnEnd,
        ]);
    }
    steps
}

/// Notes once a second what each machine holds and how it stands, and what
/// macOS says of its memory.
async fn watches(notes: Arc<OnReal>, socket: String) {
    let mut before = BTreeMap::new();
    let mut names: Vec<String> = Vec::new();
    loop {
        let next = Instant::now() + Duration::from_secs(1);
        let listed = own_computer::calls(&socket)
            .0
            .list_machines(ListMachinesRequest {})
            .await;
        let Ok(listed) = listed else { continue };
        let mut machines = listed.into_inner().machines;
        machines.sort_by_key(|one| one.made_at_ms);
        let mut held = String::new();
        for one in &machines {
            if !names.contains(&one.name) {
                names.push(one.name.clone());
            }
            let at = names.iter().position(|name| *name == one.name).unwrap() + 1;
            let power = one.power();
            if before.insert(at, power) != Some(power) {
                notes.note(&format!("# {at} is {power:?} {}", one.problem));
            }
            let letter = match power {
                MachinePower::Running => "",
                MachinePower::Paused => "P",
                MachinePower::Asleep => "z",
                MachinePower::Starting => "+",
                MachinePower::Stopping => "-",
                _ => "!",
            };
            held.push_str(&format!(" {at}:{}{letter}", one.held_memory_mib));
            if one.ran_out_of_memory {
                notes.note(&format!("# {at} RAN OUT OF MEMORY"));
            }
        }
        let all: u64 = machines.iter().map(|one| one.held_memory_mib).sum();
        let level = os::system::memory_level().unwrap();
        let pressure = match (level.is_critical, level.is_warning) {
            (true, _) => "CRITICAL",
            (_, true) => "warning",
            _ => "normal",
        };
        notes.note(&format!(
            "mac free {}% {pressure}, sandboxes {all} MB:{held}",
            level.free_percent
        ));
        tokio::time::sleep_until(next.into()).await;
    }
}

/// Has the agent in each of `chats` begin a turn that ends with a build.
async fn asks(world: &mut World, chats: &[(Uuid, Uuid)]) {
    for &(sandbox, agent) in chats {
        (world.sandbox, world.agent) = (sandbox, agent);
        world.send(DESK, "Build it.").await.unwrap();
    }
}

/// Runs `script` on the machine of the sandbox `of`, once it is up.
async fn on(world: &World, of: Uuid, script: &str) -> String {
    let ran = world.until("a command to be run", || async {
        let all = world.machines().await;
        let is_its = |one: &Machine| one.name.sandbox() == Some(*of.as_bytes());
        let its = all.into_iter().find(is_its).ok_or("no machine")?;
        let ran = world.ground.provider().run(&its.id, script, b"").await;
        ran.map_err(|error| error.to_string())
    });
    String::from_utf8(ran.await.unwrap().stdout).unwrap()
}

/// Waits until each of `chats` says that it built, and what it built is right.
/// None is looked at meanwhile: that keeps it from being stopped.
async fn until_built(world: &World, chats: &[(Uuid, Uuid)]) {
    let asked = Instant::now();
    let done = chats.iter().enumerate().map(|(at, chat)| async move {
        let built = until_within("a build", BUILDS_WITHIN, || async {
            let rows = rows(world, *chat).await;
            let last = |of: &str| rows.iter().rposition(|row| row.contains(of));
            (last("Built") > last("Build it."))
                .then_some(())
                .ok_or(format!("{rows:?}"))
        });
        built.await.unwrap();
        let what = format!("# {} of {} has built", at + 1, chats.len());
        world.ground.took(&what, asked);
        on(world, chat.0, "cat $(ls -t /root/result-* | head -n 1)").await
    });
    let said = futures_util::future::join_all(done).await;
    let is_right = |one: &String| one.starts_with("0 ") && *one == said[0];
    assert!(said.iter().all(is_right), "{said:?}");
}

async fn rows(world: &World, (host, agent): (Uuid, Uuid)) -> Vec<String> {
    let chat = store::AgentKey {
        host: host.as_bytes().to_vec(),
        agent: agent.as_bytes().to_vec(),
    };
    let runtime = world.net.runtime(DESK).unwrap();
    let rows = runtime.read_store(move |store| store.last_n(&chat, 20).unwrap_or_default());
    rows.await
        .unwrap()
        .into_iter()
        .map(|row| row.text)
        .collect()
}

/// Eight of them are awake, one builds, and then all do. None is ended: some
/// are stopped, and each goes on by itself and finishes what it was at.
#[tokio::test(flavor = "multi_thread")]
async fn eight_are_awake_and_all_build_at_once() {
    let mut world = World::on_this_computer(builds()).await;
    let notes = notes(&world);
    has_a_copy(&world).await;
    let socket = Real::asked_for().unwrap().provider_key();
    let watching = tokio::spawn(watches(notes.clone(), socket));
    let mut all = vec![(world.sandbox, world.agent)];
    while all.len() < 8 {
        // At work, with little to do: one that does nothing may sleep.
        let last = &all[all.len() - 1..];
        on(&world, last[0].0, "touch /opt/builds /opt/waits").await;
        asks(&mut world, last).await;
        all.push(another(&mut world));
        world.start(DESK).await;
        world.until_says(DESK, "Reply 1.").await;
    }
    on(&world, all[7].0, "touch /opt/builds /opt/waits").await;
    asks(&mut world, &all[7..]).await;
    // Each counts for what it holds once it has been up for a minute.
    tokio::time::sleep(Duration::from_secs(60)).await;
    let awake = async || {
        let all = world.machines().await;
        let awake = all.iter().filter(|one| one.power == Power::Running);
        awake.count()
    };
    assert_eq!(awake().await, 8);

    notes.note("# one builds");
    on(&world, all[0].0, "rm /opt/waits").await;
    until_built(&world, &all[..1]).await;
    assert_eq!(awake().await, 8, "none had to stop for one");

    notes.note("# all build");
    asks(&mut world, &all[..1]).await;
    for (sandbox, _) in &all[1..] {
        on(&world, *sandbox, "rm /opt/waits").await;
    }
    until_built(&world, &all).await;
    watching.abort();
    world.end().await;
}
