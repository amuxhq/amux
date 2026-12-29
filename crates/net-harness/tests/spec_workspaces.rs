//! Starting an agent in a new workspace from another host, across real
//! daemons on a loopback link with real agents on the fakes. The desk holds a
//! repository; the laptop asks for agents there. The desk answers with the
//! row at its final folder and makes the worktree after.

use std::path::Path;

use net_harness::{HostDecl, Net, PATIENCE, Topology, until};
use wire::inventory_event;

/// The desk, holding the repository `site`, and the laptop, linked.
fn topology() -> Topology {
    let files = std::collections::BTreeMap::from([(
        "site/README.md".to_owned(),
        "# The site\n".to_owned(),
    )]);
    Topology::new()
        .host_decl(HostDecl {
            name: "desk".to_owned(),
            repositories: vec!["site".to_owned()],
            files,
            ..HostDecl::default()
        })
        .host("laptop")
        .link("desk", "laptop")
}

/// The laptop asks for an agent named `name` in a new workspace of the
/// desk's repository.
async fn create(net: &Net, name: &str) -> wire::Agent {
    let desk = net.host("desk").unwrap();
    let site = desk.work.with_file_name("repositories").join("site");
    let laptop = net.person("laptop").await.unwrap();
    let desk = laptop.inventory().resolve_host("desk").await.unwrap();
    laptop
        .host(desk.host_id())
        .agents()
        .create(wire::CreateAgentRequest {
            agent_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
            name: Some(name.to_owned()),
            folder: site.to_string_lossy().into_owned(),
            provider: wire::agents::CLAUDE.into(),
            new_worktree: Some(wire::NewWorktree::default()),
            ..wire::CreateAgentRequest::default()
        })
        .await
        .unwrap()
}

/// The agent's row as `host`'s inventory lists it, once `done` holds for
/// it.
async fn row_on(
    net: &Net,
    host: &str,
    agent: &wire::Agent,
    what: &str,
    done: impl Fn(&wire::Agent) -> bool,
) -> wire::Agent {
    let runtime = net.runtime(host).unwrap();
    until(what, || async {
        let mut inventory = runtime
            .subscribe_inventory()
            .await
            .map_err(|error| error.to_string())?;
        let mut row = None;
        loop {
            let event = tokio::time::timeout(PATIENCE, inventory.next())
                .await
                .map_err(|_| "the inventory did not catch up".to_owned())?
                .ok_or_else(|| "the inventory ended".to_owned())?;
            match &event.of {
                Some(inventory_event::Of::Agent(listed)) if listed.agent_id == agent.agent_id => {
                    row = Some(listed.clone());
                }
                Some(inventory_event::Of::CaughtUp(_)) => break,
                _ => {}
            }
        }
        let row = row.ok_or_else(|| "not listed yet".to_owned())?;
        if done(&row) {
            Ok(row)
        } else {
            Err(format!("folder {} not ready", row.folder))
        }
    })
    .await
    .unwrap()
}

async fn made_on(net: &Net, host: &str, agent: &wire::Agent) -> wire::Agent {
    let runtime = net.runtime(host).unwrap();
    let key = store::AgentKey {
        host: agent.host_id.clone(),
        agent: agent.agent_id.clone(),
    };
    until("the worktree made", || {
        let runtime = runtime.clone();
        let key = key.clone();
        async move {
            let creating = runtime
                .read_store(move |store| store.is_creating(&key).unwrap())
                .await
                .map_err(|error| error.to_string())?;
            if creating {
                Err("still creating".to_owned())
            } else {
                Ok(())
            }
        }
    })
    .await
    .unwrap();
    row_on(net, host, agent, "the worktree row", |_| true).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_worktree_from_another_host_is_answered_first_and_replicated() {
    let net = Net::start(topology()).await.unwrap();

    let agent = create(&net, "fix-header").await;
    let worktree = net
        .host("desk")
        .unwrap()
        .data_dir
        .join(node::WORKTREES)
        .join("site")
        .join("fix-header");
    let on_desk = made_on(&net, "desk", &agent).await;
    assert_eq!(
        Path::new(&agent.folder),
        // Canonical in its plain form, as amux writes a folder (on Windows
        // without the `\\?\` prefix).
        os::fs::plain(worktree.canonicalize().unwrap()),
        "answered at its final folder"
    );
    assert!(worktree.join("README.md").is_file());
    let on_laptop = row_on(&net, "laptop", &agent, "the replica", |_| true).await;
    assert_eq!(on_laptop.folder, on_desk.folder);

    let preview = net
        .person("laptop")
        .await
        .unwrap()
        .agent(&wire::AgentRef {
            host_id: on_laptop.host_id.clone(),
            agent_id: on_laptop.agent_id.clone(),
        })
        .preview_delete()
        .await
        .expect("the desk previews the delete for the laptop's client")
        .expect("preview_delete is implemented");
    assert!(
        preview.removes_workspace,
        "the laptop's client is told the worktree goes: {preview:?}"
    );

    net.shutdown().await.unwrap();
}

/// The laptop deletes an agent on the desk whose worktree has work nobody
/// committed, saying `discard`.
async fn delete_from_laptop(net: &Net, agent: &wire::Agent, discard: bool) {
    net.person("laptop")
        .await
        .unwrap()
        .agent(agent)
        .delete(discard)
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_from_another_host_discards_a_worktrees_changes_only_when_it_says_so() {
    let net = Net::start(topology()).await.unwrap();
    let mut agents = Vec::new();
    for name in ["keep-draft", "lose-draft"] {
        let agent = create(&net, name).await;
        made_on(&net, "desk", &agent).await;
        std::fs::write(Path::new(&agent.folder).join("draft.txt"), "draft\n").unwrap();
        agents.push(agent);
    }
    let made = agents;

    delete_from_laptop(&net, &made[0], false).await;
    delete_from_laptop(&net, &made[1], true).await;
    until("the discarded worktree to go", || async {
        if Path::new(&made[1].folder).exists() {
            Err("still there")
        } else {
            Ok(())
        }
    })
    .await
    .unwrap();
    assert!(
        Path::new(&made[0].folder).join("draft.txt").is_file(),
        "a delete that did not say so keeps the work"
    );
    let site = net
        .host("desk")
        .unwrap()
        .work
        .with_file_name("repositories")
        .join("site");
    let marker = site.join(".git/worktrees/keep-draft/amux-owner");
    until("the kept worktree to be no longer amux's", || async {
        if marker.exists() {
            Err("still marked")
        } else {
            Ok(())
        }
    })
    .await
    .unwrap();

    net.shutdown().await.unwrap();
}
