//! What an agent in a sandbox knows of its person's secrets, and does with
//! one: it is told what each is called and is for, and no machine is given a
//! key, locked or not.

use futures_util::StreamExt as _;
use net_harness::until;
use provider_fakes::script::{Step, Tool, ToolClass};
use sandbox_core::provider::Power;
use ui_state::ItemBody;
use wire::Kind;
use wire::approval_service_client::ApprovalServiceClient;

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
    let said = said.expect("it asked for the list");
    // An empty one is told in words.
    serde_json::from_str(&said).unwrap_or(serde_json::Value::String(said))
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

/// It asks for a saved one by the name it was told, and the device that opens
/// it allows that. The sandbox has no way to the made-up website, but it was
/// given the key to go there with, and keeps it nowhere. A name that is only
/// like the secret's is refused, and nobody is asked.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_in_a_sandbox_asks_for_a_saved_secret_and_a_laptop_allows_it() {
    let asks = |name: &str| {
        Step::Tool(Tool {
            name: Some("mcp__amux__request_with_secret".into()),
            class: ToolClass::Consequential,
            input: Some(serde_json::json!({
                "secrets": { "key": { "saved": name } },
                "method": "GET",
                "url": "https://nowhere.invalid/v1/charges",
                "headers": { "Authorization": "Bearer {{key}}" },
                "why": "To see which payments failed",
            })),
            outcome: Default::default(),
            wait_for: None,
        })
    };
    let steps = vec![
        asks("stripe"),
        asks("Stripe"),
        text("I asked for it."),
        Step::TurnEnd,
        text("I can't get there."),
        Step::TurnEnd,
    ];
    let world = World::new(&["desk", "laptop"], quick(), steps).await;
    let laptop = App::open(&world.net, "laptop", &Pretend::new()).await;
    let vault = laptop.save("Stripe", PLANTED).await;
    let runtime = world.net.runtime("desk").unwrap();
    until("the desk to hear of it", || async {
        let there = runtime.shared().read(|list| list.under("secret/").count());
        (there == 1).then_some(()).ok_or(there)
    })
    .await
    .unwrap();
    drop(runtime);
    world.start("desk").await;
    world.until_says("laptop", "I asked for it.").await;

    let agent = world.agent;
    let runtime = world.net.runtime("laptop").unwrap();
    let row = runtime.read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap());
    let asked = row.await.unwrap().unwrap().approvals.unwrap();
    assert_eq!(asked.waiting.len(), 1, "one for the exact name");
    let wanted = &asked.waiting[0].secrets[0];
    assert_eq!((&*wanted.name, &wanted.new), ("Stripe", &None));
    assert_eq!(wanted.description, "restricted", "as the list says");
    let key = laptop.opens("Stripe").await.unwrap();
    let given = wire::GivenSecret {
        placeholder: "key".to_owned(),
        name: "Stripe".to_owned(),
        description: "restricted".to_owned(),
        key: key.into_bytes(),
        unsaved: false,
    };
    let answer = wire::AnswerApprovalRequest {
        request_id: asked.waiting[0].request_id.clone(),
        answer: Some(wire::answer_approval_request::Answer::Allowed(
            wire::Allowed { given: vec![given] },
        )),
    };
    let there = laptop.client.carried_to(world.sandbox.as_bytes()).unwrap();
    let origin = there.origin();
    let mut there = ApprovalServiceClient::with_origin(there, origin);
    there.answer_approval(answer).await.unwrap();
    world.until_says("desk", "I can't get there.").await;

    for (path, bytes) in on_the_disk(&world).await {
        for what in [PLANTED.as_bytes(), vault.as_bytes()] {
            assert!(!has(&bytes, what), "{path:?} has what no sandbox may");
        }
    }
    drop((laptop, runtime));
    world.end().await;
}

/// A command that the person types in a sandbox's terminal is allowed from
/// their laptop, though a sandbox has no secret, locked or not.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_in_a_sandboxs_terminal_is_allowed_from_a_laptop() {
    let steps = vec![text("The shop is open."), Step::TurnEnd];
    let world = World::new(&["desk", "laptop"], quick(), steps).await;
    let laptop = App::open(&world.net, "laptop", &Pretend::new()).await;
    laptop.save("Fly", PLANTED).await;
    world.start("desk").await;
    world.until_says("laptop", "The shop is open.").await;

    let typed = "amux secret run --env TOKEN=fly -- sh -c 'echo ${#TOKEN} letters'";
    let allows = async {
        let asked = until("the laptop to be asked", || async {
            let mut events = laptop.client.inventory().subscribe().await.unwrap();
            // It is told of every host before anything else happens.
            for _ in 0..1000 {
                let event = events.next().await.ok_or("it ended")?.unwrap();
                if let Some(wire::inventory_event::Of::Host(entry)) = event.of
                    && entry.host_id() == world.sandbox.as_bytes()
                {
                    return entry.approvals.first().cloned().ok_or("nothing waits");
                }
            }
            Err("the sandbox is not there")
        });
        let asked = asked.await.unwrap();
        let key = laptop.opens("Fly").await.unwrap();
        let given = wire::GivenSecret {
            placeholder: "TOKEN".to_owned(),
            name: "Fly".to_owned(),
            key: key.into_bytes(),
            ..wire::GivenSecret::default()
        };
        let allowed = wire::Allowed { given: vec![given] };
        let answer = wire::AnswerApprovalRequest {
            request_id: asked.request_id,
            answer: Some(wire::answer_approval_request::Answer::Allowed(allowed)),
        };
        let there = laptop.client.carried_to(world.sandbox.as_bytes()).unwrap();
        let origin = there.origin();
        let mut there = ApprovalServiceClient::with_origin(there, origin);
        there.answer_approval(answer).await.unwrap();
    };
    let (said, ()) = tokio::join!(world.on_machine(typed), allows);
    assert_eq!(said, format!("{} letters\n", PLANTED.len()));
    drop(laptop);
    world.end().await;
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
    let none = listed(&world, 2).await;
    assert!(none.as_str().unwrap().starts_with("There are none."));
    drop(laptop);
    world.end().await;
}
