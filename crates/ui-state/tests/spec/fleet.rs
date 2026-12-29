//! The fleet: hosts, agent rows and families from the inventory stream.

use ui_state::{AgentKey, Attention, Connection, FleetMsg, FleetState};
use wire::{Agent, AgentRef, HostEntry, InventoryEvent, Lifecycle, Phase, inventory_event};

fn row(host: &str, id: &str, phase: Phase, parent: Option<(&str, &str)>) -> Agent {
    Agent {
        agent_id: id.as_bytes().to_vec(),
        host_id: host.as_bytes().to_vec(),
        kind: wire::Kind::Claude as i32,
        name: id.into(),
        lifecycle: Lifecycle::Live as i32,
        status: wire::AgentStatus::in_phase(phase),
        parent: parent.map(|(host, id)| AgentRef {
            host_id: host.as_bytes().to_vec(),
            agent_id: id.as_bytes().to_vec(),
        }),
        incarnation: 1,
        ..Agent::default()
    }
}

fn at(host: &str, id: &str) -> AgentKey {
    AgentKey {
        host: host.as_bytes().to_vec(),
        agent: id.as_bytes().to_vec(),
    }
}

fn ev(of: inventory_event::Of) -> FleetMsg {
    FleetMsg::Event(Box::new(InventoryEvent { of: Some(of) }))
}

fn host(id: &str) -> FleetMsg {
    ev(inventory_event::Of::Host(HostEntry {
        host: Some(wire::Host {
            host_id: id.as_bytes().to_vec(),
            name: id.into(),
            ..Default::default()
        }),
        ..Default::default()
    }))
}

fn agent(agent: Agent) -> FleetMsg {
    ev(inventory_event::Of::Agent(agent))
}

fn caught_up() -> FleetMsg {
    ev(inventory_event::Of::CaughtUp(wire::CaughtUp {
        revision: 0,
    }))
}

fn family() -> FleetState {
    let mut fleet = FleetState::new();
    for msg in [
        host("a"),
        host("b"),
        agent(row("a", "parent", Phase::Idle, None)),
        agent(row("b", "child", Phase::Working, Some(("a", "parent")))),
        agent(row("a", "grandchild", Phase::Idle, Some(("b", "child")))),
        agent(row("a", "loner", Phase::Working, None)),
        caught_up(),
    ] {
        fleet.update(msg);
    }
    fleet
}

#[test]
fn families_follow_parent_edges_across_hosts() {
    let fleet = family();
    assert!(fleet.caught_up());
    let roots: Vec<&str> = fleet.roots().map(|agent| agent.name.as_str()).collect();
    assert_eq!(roots, ["loner", "parent"]);
    let members: Vec<&str> = fleet
        .family(&at("a", "parent"))
        .iter()
        .map(|agent| agent.name.as_str())
        .collect();
    assert_eq!(members, ["parent", "child", "grandchild"]);
    assert_eq!(fleet.root(&at("a", "grandchild")), at("a", "parent"));
    assert_eq!(fleet.parent(&at("b", "child")).unwrap().name, "parent");
}

#[test]
fn a_family_is_as_loud_as_its_loudest_descendant() {
    let mut fleet = family();
    assert_eq!(
        fleet.family_attention(&at("a", "parent")),
        Some(Attention::Working)
    );
    let changed = fleet.update(agent(row(
        "a",
        "grandchild",
        Phase::NeedsYou,
        Some(("b", "child")),
    )));
    for touched in [at("a", "grandchild"), at("b", "child"), at("a", "parent")] {
        assert!(
            changed.contains(&touched),
            "the grandchild and every ancestor may redraw"
        );
    }
    assert!(!changed.contains(&at("a", "loner")));
    assert_eq!(
        fleet.family_attention(&at("a", "parent")),
        Some(Attention::NeedsYou)
    );
    assert_eq!(
        fleet.family_attention(&at("b", "child")),
        Some(Attention::NeedsYou)
    );
    let mut exited = row("a", "grandchild", Phase::NeedsYou, Some(("b", "child")));
    exited.lifecycle = Lifecycle::Exited as i32;
    fleet.update(agent(exited));
    assert_eq!(
        fleet.family_attention(&at("a", "parent")),
        Some(Attention::Working)
    );
}

#[test]
fn a_removed_parent_leaves_its_children_heading_their_own_family() {
    let mut fleet = family();
    fleet.update(ev(inventory_event::Of::AgentRemoved(wire::AgentRemoved {
        host_id: b"a".to_vec(),
        agent_id: b"parent".to_vec(),
    })));
    let roots: Vec<&str> = fleet.roots().map(|agent| agent.name.as_str()).collect();
    assert_eq!(roots, ["loner", "child"]);
}

#[test]
fn a_relist_after_reconnect_drops_what_was_not_listed_again() {
    let mut fleet = family();
    fleet.update(FleetMsg::Connection(Connection::Reconnecting));
    assert!(!fleet.caught_up());
    for msg in [
        host("a"),
        agent(row("a", "parent", Phase::Idle, None)),
        agent(row("a", "loner", Phase::Idle, None)),
    ] {
        fleet.update(msg);
    }
    assert_eq!(
        fleet.agents().count(),
        4,
        "nothing is dropped before CaughtUp"
    );
    fleet.update(caught_up());
    let names: Vec<&str> = fleet.agents().map(|agent| agent.name.as_str()).collect();
    assert_eq!(names, ["loner", "parent"]);
    assert!(fleet.host(b"b").is_none());
}

#[test]
fn a_stand_in_outlives_a_relisting_only_until_its_host_made_it() {
    let relist = |fleet: &mut FleetState| {
        fleet.update(FleetMsg::Connection(Connection::Reconnecting));
        fleet.update(host("a"));
        fleet.update(agent(row("a", "parent", Phase::Idle, None)));
        fleet.update(caught_up());
    };
    let mut fleet = family();
    fleet.update(FleetMsg::StandIn(Box::new(row(
        "a",
        "new",
        Phase::Starting,
        None,
    ))));
    assert!(fleet.agent(&at("a", "new")).is_some());
    assert!(fleet.listed(&at("a", "new")).is_none());
    relist(&mut fleet);
    assert!(fleet.agent(&at("a", "new")).is_some(), "not yet made");
    fleet.update(FleetMsg::StandInMade(at("a", "new")));
    relist(&mut fleet);
    assert!(fleet.agent(&at("a", "new")).is_none(), "made, then gone");

    let mut fleet = family();
    fleet.update(FleetMsg::StandIn(Box::new(row(
        "a",
        "new",
        Phase::Starting,
        None,
    ))));
    fleet.update(agent(row("a", "new", Phase::Idle, None)));
    assert!(fleet.listed(&at("a", "new")).is_some());
    fleet.update(FleetMsg::DropStandIn(at("a", "new")));
    assert!(fleet.agent(&at("a", "new")).is_some(), "a listed row stays");
}

fn online(id: &str) -> FleetMsg {
    ev(inventory_event::Of::Host(HostEntry::trusted_host(
        id.as_bytes().to_vec(),
        id,
        wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Unspecified)),
    )))
}

fn offline(id: &str) -> FleetMsg {
    ev(inventory_event::Of::Host(HostEntry::trusted_host(
        id.as_bytes().to_vec(),
        id,
        wire::trusted::Reach::Offline(wire::Offline::default()),
    )))
}

/// A link counts once, when the host is first read online after reading
/// it otherwise: listings that read the same link agree on its count, and
/// one read after the link went and came back does not, whichever
/// listings a screen looked at in between.
#[test]
fn each_link_read_coming_up_counts_once() {
    let mut fleet = FleetState::new();
    assert_eq!(fleet.links(b"a"), 0, "never read");
    fleet.update(offline("a"));
    assert_eq!(fleet.links(b"a"), 0, "never linked");
    fleet.update(online("a"));
    assert_eq!(fleet.links(b"a"), 1);
    fleet.update(online("a"));
    assert_eq!(fleet.links(b"a"), 1, "the same link read again");
    fleet.update(offline("a"));
    assert_eq!(fleet.links(b"a"), 1);
    fleet.update(online("a"));
    assert_eq!(fleet.links(b"a"), 2, "another link");
    assert_eq!(fleet.links(b"b"), 0, "each host counts its own");
}

/// A stop that could not reach a host this client still read as online,
/// as when its own daemon restarts, is held; the stream that reopens names
/// the host online again with no away in between, and the stop goes.
#[test]
fn a_close_held_while_its_host_read_online_goes_when_the_host_is_listed_again() {
    let mut fleet = FleetState::new();
    for msg in [
        online("a"),
        agent(row("a", "worker", Phase::Working, None)),
        caught_up(),
    ] {
        fleet.update(msg);
    }
    let listing = fleet.listings();
    fleet.update(FleetMsg::HoldClose {
        agent: at("a", "worker"),
        listing,
    });
    assert!(fleet.close_held(&at("a", "worker")));
    assert!(fleet.take_released_closes().is_empty());
    for msg in [
        FleetMsg::Connection(Connection::Reconnecting),
        FleetMsg::Connection(Connection::Live),
        online("a"),
        agent(row("a", "worker", Phase::Working, None)),
        caught_up(),
    ] {
        fleet.update(msg);
    }
    assert_eq!(fleet.take_released_closes(), [at("a", "worker")]);
    assert!(!fleet.close_held(&at("a", "worker")));
}

/// The stream can reopen and list the host online before the failed stop
/// is held: that listing already said the host is back, and the stop goes
/// at once. One held mid-listing goes when the listing ends.
#[test]
fn a_close_held_after_its_host_was_listed_again_goes_at_once() {
    let mut fleet = FleetState::new();
    for msg in [
        online("a"),
        agent(row("a", "worker", Phase::Working, None)),
        agent(row("a", "other", Phase::Working, None)),
        caught_up(),
    ] {
        fleet.update(msg);
    }
    let left = fleet.listings();
    for msg in [
        FleetMsg::Connection(Connection::Reconnecting),
        FleetMsg::Connection(Connection::Live),
        online("a"),
        agent(row("a", "worker", Phase::Working, None)),
        agent(row("a", "other", Phase::Working, None)),
        caught_up(),
    ] {
        fleet.update(msg);
    }
    fleet.update(FleetMsg::HoldClose {
        agent: at("a", "worker"),
        listing: left,
    });
    assert_eq!(fleet.take_released_closes(), [at("a", "worker")]);
    assert!(!fleet.close_held(&at("a", "worker")));

    let left = fleet.listings();
    fleet.update(FleetMsg::Connection(Connection::Reconnecting));
    fleet.update(FleetMsg::Connection(Connection::Live));
    fleet.update(online("a"));
    fleet.update(FleetMsg::HoldClose {
        agent: at("a", "other"),
        listing: left,
    });
    assert!(fleet.close_held(&at("a", "other")));
    fleet.update(agent(row("a", "other", Phase::Working, None)));
    fleet.update(caught_up());
    assert_eq!(fleet.take_released_closes(), [at("a", "other")]);
}

/// A stop that failed under the newest listing waits for the next word of
/// its host, so a host that cannot take it is not asked again and again.
#[test]
fn a_close_held_under_the_newest_listing_waits_for_its_host() {
    let mut fleet = FleetState::new();
    for msg in [
        online("a"),
        agent(row("a", "worker", Phase::Working, None)),
        caught_up(),
    ] {
        fleet.update(msg);
    }
    let listing = fleet.listings();
    fleet.update(FleetMsg::HoldClose {
        agent: at("a", "worker"),
        listing,
    });
    assert!(fleet.take_released_closes().is_empty());
    assert!(fleet.close_held(&at("a", "worker")));
}

/// A held stop the end of a listing sends again leaves its row changed, so
/// clients stop drawing it held with Cancel.
#[test]
fn a_stop_released_at_a_listings_end_changes_its_row() {
    let mut fleet = FleetState::new();
    for msg in [
        online("a"),
        agent(row("a", "worker", Phase::Working, None)),
        caught_up(),
    ] {
        fleet.update(msg);
    }
    let left = fleet.listings();
    fleet.update(FleetMsg::Connection(Connection::Reconnecting));
    fleet.update(FleetMsg::Connection(Connection::Live));
    fleet.update(online("a"));
    fleet.update(FleetMsg::HoldClose {
        agent: at("a", "worker"),
        listing: left,
    });
    fleet.update(agent(row("a", "worker", Phase::Working, None)));
    let changed = fleet.update(caught_up());
    assert_eq!(fleet.take_released_closes(), [at("a", "worker")]);
    assert!(
        changed.contains(&at("a", "worker")),
        "the released stop's row did not change: {changed:?}"
    );
}

fn totals(files: u32, added: u32, removed: u32) -> Option<wire::ChangeTotals> {
    Some(wire::ChangeTotals {
        files,
        added,
        removed,
    })
}

/// A delete's warning is the agent's host's answer, never the client's own
/// reading of its rows: whether the workspace goes, its branch and that
/// branch's own commits, and what is uncommitted. Only uncommitted changes
/// the answer names are agreed to be lost; a host that could not be asked
/// leaves a warning that agrees to lose nothing.
#[test]
fn a_delete_warning_says_what_the_host_previewed() {
    use ui_state::{DeleteWarning, WorkspaceGoes};
    use wire::PreviewDeleteResponse;
    let preview =
        |removes_workspace, branch: Option<&str>, own_commits, uncommitted| PreviewDeleteResponse {
            removes_workspace,
            branch: branch.map(Into::into),
            own_commits,
            uncommitted,
            changed_copies: vec![".env".into()],
        };

    let dirty = preview(true, Some("fix"), Some(2), totals(3, 42, 7));
    let goes = DeleteWarning::previewed::<()>(Ok(Some(&dirty))).expect("the workspace goes");
    assert_eq!(
        goes,
        DeleteWarning::Goes(WorkspaceGoes {
            uncommitted: totals(3, 42, 7),
            branch: Some("fix".into()),
            branch_commits: Some(2),
            changed_copies: vec![".env".into()],
        })
    );
    assert!(goes.discards());

    let clean = preview(true, Some("fix"), Some(0), totals(0, 0, 0));
    let clean = DeleteWarning::previewed::<()>(Ok(Some(&clean))).unwrap();
    assert!(
        matches!(&clean, DeleteWarning::Goes(goes) if goes.uncommitted.is_none()),
        "no uncommitted files: {clean:?}"
    );
    assert!(!clean.discards());

    let uncounted = preview(true, Some("fix"), None, None);
    assert!(
        matches!(
            DeleteWarning::previewed::<()>(Ok(Some(&uncounted))),
            Some(DeleteWarning::Goes(goes)) if goes.branch_commits.is_none()
        ),
        "commits the host could not count stay uncounted"
    );

    let detached = preview(true, None, Some(4), None);
    assert!(
        matches!(
            DeleteWarning::previewed::<()>(Ok(Some(&detached))),
            Some(DeleteWarning::Goes(goes)) if goes.branch.is_none() && goes.branch_commits.is_none()
        ),
        "a detached head has no branch to count"
    );

    let stays = preview(false, Some("fix"), Some(2), totals(3, 42, 7));
    assert_eq!(
        DeleteWarning::previewed::<()>(Ok(Some(&stays))),
        None,
        "a workspace that stays warns of nothing, whatever it holds"
    );

    assert_eq!(
        DeleteWarning::previewed::<()>(Ok(None)),
        None,
        "a host that runs no workspaces removes none"
    );

    let failed = DeleteWarning::previewed(Err("unreachable")).unwrap();
    assert_eq!(failed, DeleteWarning::Unknown);
    assert!(!failed.discards(), "no consent without an answer");
    assert!(!DeleteWarning::Checking.discards(), "nothing named yet");
}

fn finished(id: &str, turn: u64) -> FleetMsg {
    let mut row = row("a", id, Phase::Idle, None);
    row.unseen_turn = turn;
    agent(row)
}

fn unseen(fleet: &FleetState, id: &str) -> bool {
    fleet.unseen(fleet.agent(&at("a", id)).unwrap())
}

/// What finishes in the chat in front of the person is seen as it lands,
/// and the agent's host is told which turn; what finishes elsewhere waits
/// until they go there.
#[test]
fn what_finishes_in_front_of_the_person_is_seen() {
    let mut fleet = FleetState::new();
    for msg in [
        online("a"),
        finished("open", 0),
        finished("other", 3),
        caught_up(),
        FleetMsg::Front(Some(at("a", "open"))),
        finished("open", 7),
    ] {
        fleet.update(msg);
    }
    assert!(!unseen(&fleet, "open"));
    assert!(unseen(&fleet, "other"));
    assert_eq!(fleet.take_untold_seen(), [(at("a", "open"), 7)]);
    // It stays seen until the host says so, whatever else its row says.
    fleet.update(finished("open", 7));
    assert!(!unseen(&fleet, "open"));
    assert!(fleet.take_untold_seen().is_empty(), "told once");
    fleet.update(finished("open", 0));

    let changed = fleet.update(FleetMsg::Front(Some(at("a", "other"))));
    assert_eq!(changed, [at("a", "other")], "its row reads quiet at once");
    assert_eq!(fleet.take_untold_seen(), [(at("a", "other"), 3)]);

    // Away from the chat, its next turn is news again.
    fleet.update(FleetMsg::Front(None));
    fleet.update(finished("other", 4));
    assert!(unseen(&fleet, "other"));
    assert!(fleet.take_untold_seen().is_empty());
}

/// A chat read while its agent's host is away stays read here, and the
/// host is told once it is listed online again.
#[test]
fn what_was_seen_while_a_host_was_away_is_told_when_it_is_back() {
    let mut fleet = FleetState::new();
    for msg in [
        offline("a"),
        finished("worker", 2),
        caught_up(),
        FleetMsg::Front(Some(at("a", "worker"))),
        FleetMsg::Front(None),
    ] {
        fleet.update(msg);
    }
    // The call made now fails for want of the host.
    assert_eq!(fleet.take_untold_seen(), [(at("a", "worker"), 2)]);
    assert!(!unseen(&fleet, "worker"));
    fleet.update(online("a"));
    assert_eq!(fleet.take_untold_seen(), [(at("a", "worker"), 2)]);
}
