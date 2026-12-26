//! Sandboxes: machines of a provider's, each running a real daemon that
//! only the relay reaches, made and woken by a person's devices.

use std::time::Duration;

use net_harness::observe::caught_up;
use net_harness::{HostDecl, Net, PATIENCE, Topology, until};
use node::harness::LiveRoute;
use node::{Edge, HostId, Role};
use provider_fakes::script::{Script, Step};
use sandbox_core::device::{APPLY, told};
use sandbox_core::provider::{Facts, From, MachineName, MachineRef, Power, ProviderError};
use sandbox_fakes::folders::Folders;
use sandbox_providers::SandboxProvider as _;
use support::*;

use crate::support;

const SHOP: &str = "example.com/acme/shop";

/// A device on a network of its own, signed in, whose script is what the
/// agents in its sandboxes play.
fn device(name: &str) -> HostDecl {
    HostDecl {
        name: name.to_owned(),
        account: Some("ada".to_owned()),
        router: Some(net_harness::RouterKind::Strict),
        script: Some(Script {
            steps: vec![
                Step::Text {
                    chunks: vec!["The shop is open.".into()],
                },
                Step::TurnEnd,
            ],
            ..Script::default()
        }),
        ..HostDecl::default()
    }
}

/// boat's ways, hurried: asleep in no time, with no memory after, and awake
/// as a stock machine until its disk is back.
fn forgetful() -> sandbox_fakes::rules::Traits {
    let boat = sandbox_fakes::like_boat();
    sandbox_fakes::rules::Traits {
        facts: Facts {
            memory: Some(Duration::ZERO),
            ..boat.facts
        },
        stopping: Duration::from_millis(300),
        starting: Duration::from_secs(3),
        runs_early: true,
        ..boat
    }
}

async fn until_power(provider: &Folders, wanted: Power) {
    until(&format!("the machine to be {wanted:?}"), || async {
        match provider.list().await.unwrap().machines.first() {
            Some(machine) if machine.power == wanted => Ok(()),
            other => Err(format!("{other:?}")),
        }
    })
    .await
    .unwrap();
}

/// Tells the machine how it should be, as a device would.
async fn tell(
    provider: &Folders,
    machine: &MachineRef,
    config: &wire::SandboxConfig,
) -> Result<(), ProviderError> {
    use prost::Message as _;
    let ran = provider
        .run(machine, APPLY, &config.encode_to_vec())
        .await?;
    told(&ran)
}

async fn config(net: &Net, desk: &Edge, id: HostId, agent: uuid::Uuid) -> wire::SandboxConfig {
    let runtime = net.runtime("desk").unwrap();
    let mut values = runtime
        .shared()
        .read(|list| node::shared::sandboxes::sandbox_values(list, SHOP, false));
    assert!(!values.is_empty(), "the desk says what it is");
    values.sort_by(|a, b| a.name.cmp(&b.name));
    let facts = forgetful().facts;
    wire::SandboxConfig {
        sandbox_id: id.as_bytes().to_vec(),
        machine: "m".into(),
        values,
        cloud: Some(desk.new_sandbox_token(id).await.unwrap()),
        work: Some(wire::sandbox_config::Work::Task(wire::CreateAgentRequest {
            agent_id: agent.as_bytes().to_vec(),
            name: Some("open-the-shop".into()),
            provider: "claude".into(),
            initial_prompt: Some(net_harness::submission(
                b"open-the-shop-01",
                "Open the shop.",
            )),
            ..wire::CreateAgentRequest::default()
        })),
        repository: Some(wire::SandboxRepository {
            address: SHOP.into(),
            git_name: "Ada".into(),
            git_email: "ada@example.com".into(),
            ..wire::SandboxRepository::default()
        }),
        sleep_with: facts.sleeps_itself,
        stay_awake_with: facts.stays_awake,
        forgets: facts.memory.is_some(),
        idle_seconds: 2,
        sent_at_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64,
        ..wire::SandboxConfig::default()
    }
}

/// A machine whose memory is gone after a sleep wakes as an ordinary
/// restart: its device keeps the copy it has of the chat, because the
/// sandbox recorded that it had finished. Told while its disk is still on
/// its way, it does not set itself up over the chat it had.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_does_its_task_sleeps_and_wakes_with_no_memory_and_its_copies_stand() {
    let topology = Topology::new().relay(&["ada"]).host_decl(device("desk"));
    let net = Net::start(topology).await.unwrap();
    net.repository(
        "acme/shop",
        &[(".agents/setup", "echo ready > node_modules\n")],
    )
    .unwrap();
    let provider = net.pretend_provider("desk", forgetful()).unwrap();
    let desk = edge(&net, "desk");
    let (id, agent) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let mut config = config(&net, &desk, id, agent).await;

    let name = MachineName::new("abc123", id.as_bytes(), 1);
    let size = provider.facts().default_size;
    let machine = provider.create(&name, &From::Base, size).await.unwrap().id;
    let (identity, pubkey) = node::harness::DeviceIdentity::new_key().unwrap();
    config.pubkey.clone_from(&pubkey);
    config.identity = identity;
    tell(&provider, &machine, &config).await.unwrap();
    config.identity.clear();
    let sandbox = wire::SharedDevice {
        name: "sandbox".into(),
        pubkey,
        ..wire::SharedDevice::default()
    };
    let role = Role::Sandbox { started_for: None };
    desk.assign(id, sandbox, role).await.unwrap();

    let said =
        |events: &[wire::SessionEvent]| caught_up(events) && says(events, "The shop is open.");
    until("the desk to list the sandbox's agent", || async {
        let runtime = net.runtime("desk").unwrap();
        let row = runtime
            .read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap())
            .await
            .unwrap();
        let machines = provider.list().await.unwrap().machines;
        let power = machines.first().map(|machine| machine.power);
        row.map(drop)
            .ok_or(format!("{:?}, {power:?}", desk.via(id).await))
    })
    .await
    .unwrap();
    let mut chat = net
        .observe_id("desk", "the agent", agent, 10)
        .await
        .unwrap();
    chat.observe_until(said, PATIENCE).await.unwrap();

    let generation = || async {
        let runtime = net.runtime("desk").unwrap();
        runtime
            .read_store(move |store| store.host_generation(id.as_bytes()).unwrap())
            .await
            .unwrap()
    };
    let shop = provider.folder(&machine).join("home/work/shop");
    assert!(shop.join("node_modules").exists(), "it was not set up");
    let branch = std::fs::read_to_string(shop.join(".git/HEAD")).unwrap();
    assert_eq!(branch, "ref: refs/heads/open-the-shop\n");
    let before = generation().await;
    assert!(before.is_some());
    until_power(&provider, Power::Asleep).await;

    provider.start(&machine, size).await.unwrap();
    let stock = provider.folder(&machine).join("root");
    let refused = tell(&provider, &machine, &config).await;
    assert!(refused.is_err(), "a machine without its disk was set up");
    assert!(!stock.exists(), "something was made on it");
    until_power(&provider, Power::Running).await;
    tell(&provider, &machine, &config).await.unwrap();
    until("the desk to reach it again", || async {
        match desk.via(id).await {
            LiveRoute::Relay => Ok(()),
            other => Err(format!("{other:?}")),
        }
    })
    .await
    .unwrap();
    let mut again = net
        .observe_id("desk", "the agent", agent, 10)
        .await
        .unwrap();
    again.observe_until(said, PATIENCE).await.unwrap();
    assert_eq!(generation().await, before, "it is read as a clean restart");
    drop(provider);
    net.shutdown().await.unwrap();
}
