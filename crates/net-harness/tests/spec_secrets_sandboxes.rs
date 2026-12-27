//! What an agent in a sandbox knows of its person's secrets, and does with
//! one: it is told what each is called and is for, and no machine is given a
//! key, locked or not.

use net_harness::until;
use provider_fakes::script::{Step, Tool, ToolClass};
use sandbox_core::provider::Power;
use ui_state::ItemBody;
use wire::Kind;

use crate::spec_sandboxes::{World, quick};
use crate::spec_secrets::{App, Pretend};
use crate::spec_shared::files_under;
use crate::support::ground::Ground;
use crate::support::text;

const PLANTED: &str = "sk_PLANTED_for-the-sandbox";

fn lists() -> Step {
    Step::Tool(Tool {
        name: Some("mcp__amux__list_secrets".into()),
        class: ToolClass::Consequential,
        input: Some(serde_json::json!({})),
        outcome: Default::default(),
        wait_for: None,
    })
}

/// What `list_secrets` answered in `turn`, once that is over.
async fn listed(world: &World, turn: u64) -> serde_json::Value {
    world.until_turns("desk", turn as usize).await;
    let sessions = world.net.person("desk").await.unwrap().sessions();
    let items = sessions.list_items(world.agent.as_bytes(), turn, 0, 50);
    let said = items.await.unwrap().items.into_iter().find_map(|item| {
        match ItemBody::decode(Kind::Claude, &item.body) {
            ItemBody::Claude(wire::claude_item::Kind::Tool(call))
                if call.name.ends_with("list_secrets") =>
            {
                Some(call.outcome_text)
            }
            _ => None,
        }
    });
    serde_json::from_str(&said.expect("it asked for the list")).unwrap()
}

/// The files of the only machine there is, each with what it holds.
async fn on_the_disk(world: &World) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let Ground::Pretend(machines) = &world.ground else {
        panic!("only a pretend machine's disk can be read whole");
    };
    let machine = world.machines().await.remove(0);
    let mut files = Vec::new();
    files_under(&machines.folder(&machine.id), &mut files);
    let read = files.into_iter().filter_map(|path| {
        // Some come and go as they are looked at.
        let bytes = std::fs::read(&path).ok()?;
        let bytes = zstd::stream::decode_all(&*bytes).unwrap_or(bytes);
        Some((path, bytes))
    });
    read.collect()
}

fn has(bytes: &[u8], what: &[u8]) -> bool {
    bytes.windows(what.len()).any(|part| part == what)
}

/// An agent in a sandbox is told of a secret by its name, its description and
/// its websites, and of none that is deleted. Nothing on its disk names the
/// vault, or has the key or what is locked.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_in_a_sandbox_is_told_of_secrets_and_its_disk_has_none() {
    let steps = vec![
        lists(),
        text("I know of one."),
        Step::TurnEnd,
        lists(),
        text("I know of none."),
        Step::TurnEnd,
    ];
    let world = World::new(&["desk", "laptop"], quick(), steps).await;
    let laptop = App::open(&world.net, "laptop", &Pretend::new()).await;
    let vault = laptop.save("Stripe", PLANTED).await;
    let saved = laptop.now().await.secrets.remove(0);
    let secret = saved.secret.unwrap();
    let shared = |device: &str| {
        let runtime = world.net.runtime(device).unwrap();
        runtime.shared().read(|list| list.under("secret/").count())
    };
    let reaches = |count: usize| {
        until("the desk to hear of it", move || async move {
            let there = shared("desk");
            (there == count).then_some(()).ok_or(there)
        })
    };
    reaches(1).await.unwrap();

    world.start("desk").await;
    let stripe = serde_json::json!([{
        "name": "Stripe",
        "description": "restricted",
        "websites": ["api.stripe.com"],
    }]);
    assert_eq!(listed(&world, 1).await, stripe);
    let disk = on_the_disk(&world).await;
    assert!(disk.iter().any(|(_, bytes)| has(bytes, b"restricted")));
    for (path, bytes) in disk {
        for what in [PLANTED.as_bytes(), vault.as_bytes(), &secret.locked] {
            assert!(!has(&bytes, what), "{path:?} has what no sandbox may");
        }
    }

    // A machine that wakes is told all of it before its agent goes on.
    world.until_power(Power::Asleep).await;
    laptop.client.secrets().delete(&saved.id).await.unwrap();
    reaches(0).await.unwrap();
    world.send("desk", "Look again.").await.unwrap();
    assert_eq!(listed(&world, 2).await, serde_json::json!([]));
    drop(laptop);
    world.end().await;
}
