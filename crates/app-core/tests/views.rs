//! View invariants over small authored session states, and the authored
//! goldens for what no interpreter fixture reaches: an input not confirmed,
//! the exited composer, steering a queued prompt, an ask this build cannot
//! read or a dismissed ask, and the overview and composer facts.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use app_core::*;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::RngSeed;
use prost::Message;
use ui_format::*;
use ui_state::{AgentKey, Attention, FleetMsg, FleetState, InputOutcome, Key, Msg, SessionState};
use wire::{Item, Kind, Phase, SessionEvent, ToolClass, ToolState, session_event};

const KINDS: [Kind; 2] = [Kind::Claude, Kind::Codex];

/// The window's cap: more rows than any case here delivers.
const CAP: usize = 200;

fn event(of: session_event::Of) -> Msg {
    Msg::Event(SessionEvent { of: Some(of) })
}

fn body(kind: Kind, tool: Option<(&str, bool)>, text: bool) -> Vec<u8> {
    use wire::{claude_item as claude, codex_item as codex};
    let class = |explore: bool| if explore { ToolClass::Read } else { ToolClass::Consequential } as i32;
    match (kind, tool) {
        (Kind::Codex, Some((name, explore))) => wire::CodexItem {
            kind: Some(codex::Kind::Work(wire::Work {
                of: Some(wire::work::Of::Command(wire::CommandWork {
                    command: name.into(),
                    ..Default::default()
                })),
                state: ToolState::Succeeded as i32,
                class: class(explore),
                ..Default::default()
            })),
        }
        .encode_to_vec(),
        (Kind::Codex, None) if text => wire::CodexItem {
            kind: Some(codex::Kind::Message(wire::Text { complete: true })),
        }
        .encode_to_vec(),
        (Kind::Codex, None) => wire::CodexItem {
            kind: Some(codex::Kind::Prompt(wire::Prompt::default())),
        }
        .encode_to_vec(),
        (_, Some((name, explore))) => {
            let tool = wire::ClaudeToolCall {
                name: name.into(),
                state: ToolState::Succeeded as i32,
                class: class(explore),
                input: Some(interpret::tool_input(
                    name,
                    "",
                    &serde_json::json!({"file_path": "src/lib.rs"}),
                    "",
                )),
                ..Default::default()
            };
            wire::ClaudeItem {
                kind: Some(claude::Kind::Tool(tool)),
            }
            .encode_to_vec()
        }
        (_, None) if text => wire::ClaudeItem {
            kind: Some(claude::Kind::Message(wire::Text { complete: true })),
        }
        .encode_to_vec(),
        (_, None) => wire::ClaudeItem {
            kind: Some(claude::Kind::Prompt(wire::Prompt::default())),
        }
        .encode_to_vec(),
    }
}

fn item(kind: Kind, order: u64, revision: u64, tool: Option<(&str, bool)>) -> Item {
    Item {
        key: format!("k{order}"),
        order,
        revision,
        text: if tool.is_none() {
            format!("text {order}")
        } else {
            String::new()
        },
        kind: kind as i32,
        body: body(kind, tool, true),
        at_ms: order as i64 * 1000,
        ..Item::default()
    }
}

fn read(kind: Kind, order: u64, revision: u64) -> Item {
    item(kind, order, revision, Some(("Read", true)))
}

fn snapshot(kind: Kind, phase: Phase, body: Vec<u8>, queue: Vec<wire::QueuedInput>) -> Msg {
    snapshot_of(
        kind,
        phase,
        wire::Snapshot {
            body,
            ..wire::Snapshot::default()
        },
        queue,
    )
}

/// `envelope` as the interpreter of `kind` sends it in `phase`: with the
/// kind's capabilities unless it states its own.
fn snapshot_of(
    kind: Kind,
    phase: Phase,
    envelope: wire::Snapshot,
    queue: Vec<wire::QueuedInput>,
) -> Msg {
    event(session_event::Of::Snapshot(filled(
        kind, phase, envelope, queue,
    )))
}

fn filled(
    kind: Kind,
    phase: Phase,
    mut envelope: wire::Snapshot,
    queue: Vec<wire::QueuedInput>,
) -> wire::Snapshot {
    envelope.kind = kind as i32;
    envelope.queue = queue;
    let status = envelope.status.get_or_insert_default();
    status.phase = phase as i32;
    envelope
        .capabilities
        .get_or_insert_with(|| Box::new(crate::support::capabilities(kind)));
    envelope
}

/// A snapshot envelope holding `settings` and the body `body`.
fn with_settings(body: Vec<u8>, settings: wire::AgentSettings) -> wire::Snapshot {
    wire::Snapshot {
        body,
        status: Some(Box::new(wire::AgentStatus {
            settings: Some(settings),
            ..wire::AgentStatus::default()
        })),
        ..wire::Snapshot::default()
    }
}

/// Settings with these values.
fn picked(
    model: Option<&str>,
    effort: Option<&str>,
    permission: Option<&str>,
    mode: Option<&str>,
) -> wire::AgentSettings {
    wire::AgentSettings {
        model: model.map(Into::into),
        effort: effort.map(Into::into),
        permission: permission.map(Into::into),
        mode: mode.map(Into::into),
    }
}

fn caught_up() -> Msg {
    event(session_event::Of::CaughtUp(wire::CaughtUp { revision: 0 }))
}

fn page(state: &mut SessionState, items: Vec<Item>, exhausted: bool) {
    let epoch = state.epoch();
    state.update(Msg::Entries {
        entries: crate::support::item_entries(items),
        exhausted,
        epoch,
    });
}

use crate::support::{agent, all_rows, rows_with};

/// The rows the feed draws for the held items whose orders fall in
/// `orders`, with the runs `open` holds a step of opened.
fn rows_in(
    state: &SessionState,
    orders: std::ops::RangeInclusive<u64>,
    open: &HashSet<Key>,
) -> Vec<Row> {
    rows_with(state, open)
        .into_iter()
        .filter(|row| orders.contains(&row.order))
        .collect()
}

/// One step of the walk: an item at the head, a revision of a held order or a
/// page of older reads.
#[derive(Clone, Debug)]
struct Step {
    arrival: Arrival,
}

#[derive(Clone, Debug)]
enum Arrival {
    Head(u8),
    Revise(Index, u8),
    Page { exhausted: bool },
}

fn step() -> impl Strategy<Value = Step> {
    let tool = 0..3u8;
    let arrival = prop_oneof![
        2 => tool.clone().prop_map(Arrival::Head),
        1 => (any::<Index>(), tool).prop_map(|(at, tool)| Arrival::Revise(at, tool)),
        1 => prop::bool::weighted(1.0 / 7.0).prop_map(|exhausted| Arrival::Page { exhausted }),
    ];
    arrival.prop_map(|arrival| Step { arrival })
}

/// The configuration the walk runs under: a fixed seed, so a run repeats
/// exactly unless PROPTEST_RNG_SEED names another, and no regression files
/// written beside the sources (a failure prints its shrunk input).
fn cases(cases: u32) -> ProptestConfig {
    let config = ProptestConfig::default();
    let rng_seed = match config.rng_seed {
        RngSeed::Random => RngSeed::Fixed(1),
        seed => seed,
    };
    ProptestConfig {
        cases,
        rng_seed,
        failure_persistence: None,
        ..config
    }
}

proptest! {
    #![proptest_config(cases(72))]

    /// A walk of live items, revisions and pages; after every step the row
    /// invariants hold.
    #[test]
    fn row_ids_never_move(
        kind in prop::sample::select(KINDS.to_vec()),
        steps in vec(step(), 0..=58),
    ) {
        let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
        state.update(snapshot(kind, Phase::Working, vec![], vec![]));
        let start = 40;
        let mut head = start;
        state.update(event(session_event::Of::Item(read(kind, head, 1))));
        state.update(caught_up());
        // Every run open, so every item's row draws.
        for (revision, step) in (2..).zip(steps) {
            let before: Vec<Key> = all_rows(&state)
                .into_iter()
                .map(|row| row.id)
                .collect();
            let (order, tool) = match step.arrival {
                Arrival::Page { exhausted } => {
                    let oldest = state.oldest_entry().unwrap();
                    if oldest > 1 {
                        let items = (oldest.saturating_sub(3).max(1)..oldest)
                            .rev()
                            .map(|o| read(kind, o, revision))
                            .collect();
                        page(&mut state, items, exhausted);
                    }
                    (None, 0)
                }
                Arrival::Head(tool) => {
                    head += 1;
                    (Some(head), tool)
                }
                Arrival::Revise(at, tool) => {
                    (Some(start + at.index((head - start + 1) as usize) as u64), tool)
                }
            };
            if let Some(order) = order {
                let tool = match tool {
                    0 => Some(("Read", true)),
                    1 => Some(("Bash", false)),
                    _ => None,
                };
                state.update(event(session_event::Of::Item(item(
                    kind, order, revision, tool,
                ))));
            }
            let rows = all_rows(&state);
            let after: Vec<Key> = rows.iter().map(|row| row.id.clone()).collect();
            // Ids keep their relative order, and new ids arrive only at the
            // edges. A row may stop drawing (a read the agent repeats).
            let kept: Vec<&Key> = after.iter().filter(|id| before.contains(id)).collect();
            let still: Vec<&Key> = before.iter().filter(|id| after.contains(id)).collect();
            prop_assert_eq!(&kept, &still);
            if let (Some(first), Some(last)) = (still.first(), still.last()) {
                let lo = after.iter().position(|id| id == *first).unwrap();
                let hi = after.iter().position(|id| id == *last).unwrap();
                prop_assert_eq!(
                    hi - lo + 1,
                    still.len(),
                    "nothing inserted between held rows"
                );
            }
            // open_below only for the oldest run, and only while older
            // history exists.
            let transcript = state.transcript();
            let oldest = rows
                .iter()
                .find_map(|row| row.run.as_ref())
                .map(|run| &run.last);
            for row in &rows {
                if let Some(run) = &row.run
                    && run.open_below
                {
                    prop_assert_eq!(Some(&run.last), oldest);
                    prop_assert!(transcript.has_older());
                }
            }
        }
    }
}

#[test]
fn a_folded_run_draws_at_its_newest_step_and_opens_by_any_step() {
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
        state.update(snapshot(kind, Phase::Working, vec![], vec![]));
        for order in 1..=3 {
            state.update(event(session_event::Of::Item(item(
                kind, order, order, None,
            ))));
        }
        for order in 4..=8 {
            state.update(event(session_event::Of::Item(read(kind, order, order))));
        }
        state.update(event(session_event::Of::Item(item(kind, 9, 9, None))));
        let none = HashSet::new();
        let rows = rows_in(&state, 1..=9, &none);
        let orders: Vec<u64> = rows.iter().map(|row| row.order).collect();
        assert_eq!(
            orders,
            vec![1, 2, 3, 8, 9],
            "the run draws at its newest step"
        );
        let last = rows.iter().find(|row| row.order == 8).unwrap();
        let run = last.run.as_ref().unwrap();
        assert!(run.is_last());
        assert_eq!((run.last.as_str(), run.steps), ("k8", 5));
        // Every step reads the same file, which counts once.
        let app_core::Placement::Folded { counts, .. } = &last.placement else {
            panic!("{:?}", last.placement);
        };
        assert_eq!(counts.reads, 1);
        // Opened by one of its steps.
        let open: HashSet<Key> = ["k6".to_owned()].into();
        let orders: Vec<u64> = rows_in(&state, 4..=8, &open)
            .iter()
            .map(|row| row.order)
            .collect();
        assert_eq!(orders, vec![4, 5, 6, 7, 8]);
    }
}

#[test]
fn a_video_is_known_by_its_type_or_its_name() {
    let drawn = |name: &str, mime: &str| {
        let attachment = wire::Attachment {
            of: Some(wire::attachment::Of::File(wire::BlobRef {
                name: name.into(),
                mime: mime.into(),
                ..Default::default()
            })),
            ..Default::default()
        };
        match ui_format::AttachmentView::of(&attachment, &[]) {
            ui_format::AttachmentView::Video(blob) => Some(blob.mime),
            ui_format::AttachmentView::File(_) => None,
            other => panic!("{other:?}"),
        }
    };
    let video = |mime: &str| Some(mime.to_owned());
    assert_eq!(drawn("take", "Video/MP4; codecs=avc1"), video("video/mp4"));
    // A host that knows no type for a file still says what it is called.
    assert_eq!(
        drawn("demo.MP4", "application/octet-stream"),
        video("video/mp4")
    );
    assert_eq!(drawn("demo.mov", ""), video("video/quicktime"));
    assert_eq!(drawn("notes.mp4", "text/plain"), None);
    assert_eq!(drawn("demo.zip", "application/octet-stream"), None);
}

#[test]
fn attachments_keep_their_positions() {
    let image = wire::Attachment {
        of: Some(wire::attachment::Of::Image(wire::BlobRef {
            hash: vec![1; 32],
            name: "a.png".into(),
            mime: "image/png".into(),
            size: 10,
            ..Default::default()
        })),
        ..Default::default()
    };
    let text = wire::Attachment {
        of: Some(wire::attachment::Of::Text(wire::InlineText {
            name: "pasted".into(),
            text: "x\ny".into(),
        })),
        ..Default::default()
    };
    let tokens = segments(
        "see \u{FFFC} and \u{FFFC}.",
        &[image.clone(), text.clone()],
        &[],
    );
    assert_eq!(
        tokens,
        vec![
            Segment::Text("see ".into()),
            Segment::Attachment(AttachmentView::of(&image, &[])),
            Segment::Text(" and ".into()),
            Segment::Attachment(AttachmentView::of(&text, &[])),
            Segment::Text(".".into()),
        ]
    );
    assert!(matches!(
        tokens[3],
        Segment::Attachment(AttachmentView::Text { lines: 2, .. })
    ));
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
        let mut prompt = item(kind, 1, 1, None);
        prompt.body = body(kind, None, false);
        prompt.text = "\u{FFFC}first".into();
        prompt.attachments = vec![image.clone()];
        state.update(event(session_event::Of::Item(prompt)));
        let rows = all_rows(&state);
        assert_eq!(
            rows[0].kind,
            RowKind::Prompt {
                text: vec![
                    ProsePart::Attachment(AttachmentView::of(&image, &[])),
                    ProsePart::Text(Markdown::parse("first", false))
                ],
                steered: false
            }
        );
    }
}

fn fleet_entry(
    host: &str,
    id: &str,
    phase: Phase,
    parent: Option<&str>,
    since: i64,
) -> wire::Agent {
    wire::Agent {
        agent_id: id.as_bytes().to_vec(),
        host_id: host.as_bytes().to_vec(),
        kind: Kind::Claude as i32,
        provider: wire::agents::CLAUDE.into(),
        name: id.into(),
        lifecycle: wire::Lifecycle::Live as i32,
        status: Some(Box::new(wire::AgentStatus {
            phase: phase as i32,
            phase_since_ms: since,
            ..wire::AgentStatus::default()
        })),
        parent: parent.map(|parent| wire::AgentRef {
            host_id: host.as_bytes().to_vec(),
            agent_id: parent.as_bytes().to_vec(),
        }),
        ..wire::Agent::default()
    }
}

/// `agent` with its record holding `said` as what it last said.
fn last_said_on(mut agent: wire::Agent, said: Option<String>) -> wire::Agent {
    agent.status_mut().last_said = said;
    agent
}

fn listed(agent: wire::Agent) -> FleetMsg {
    FleetMsg::Event(Box::new(wire::InventoryEvent {
        of: Some(wire::inventory_event::Of::Agent(agent)),
    }))
}

fn fleet_row(host: &str, id: &str, phase: Phase, parent: Option<&str>, since: i64) -> FleetMsg {
    listed(fleet_entry(host, id, phase, parent, since))
}

/// Home as names and sections, in order.
fn home(view: &FleetView) -> Vec<(SectionKind, String)> {
    view.sections
        .iter()
        .flat_map(|section| {
            section
                .rows
                .iter()
                .map(|row| (section.kind, row.card.name.clone()))
        })
        .collect()
}

fn no_sessions() -> HashMap<AgentKey, SessionLine> {
    HashMap::new()
}

#[test]
fn a_settled_child_is_not_counted_in_its_family() {
    let mut fleet = FleetState::new();
    for msg in [
        fleet_row("a", "parent", Phase::Working, None, 100),
        fleet_row("a", "working", Phase::Working, Some("parent"), 50),
    ] {
        fleet.update(msg);
    }
    // Stopped by its parent: done with, and kept only so the parent can
    // start it again.
    let mut stopped = fleet_entry("a", "stopped", Phase::Idle, Some("parent"), 60);
    stopped.lifecycle = wire::Lifecycle::Exited as i32;
    stopped.filing = wire::Filing::Closed as i32;
    fleet.update(listed(stopped));
    let all = |_: &wire::Agent| true;
    let view = fleet_view(&fleet, b"a", &no_sessions(), &all);
    // Only the head is listed: its subagents are its own business.
    assert_eq!(home(&view), vec![(SectionKind::Working, "parent".into())]);
    let parent = &view.sections[0].rows[0].card;
    assert_eq!(parent.members, 2);
    // A search does not find it through its family either.
    let only_stopped = |agent: &wire::Agent| agent.name == "stopped";
    let view = fleet_view(&fleet, b"a", &no_sessions(), &only_stopped);
    assert!(view.sections.is_empty());
    // Nor does the chat's family header name it.
    let header = family_header(&fleet, b"a", b"parent").unwrap();
    assert_eq!(
        header
            .children
            .iter()
            .map(|child| child.card.name.as_str())
            .collect::<Vec<_>>(),
        ["working"]
    );
}

/// A parent's overview lists first the children that wait on the person, and
/// last those it has nothing more to wait for.
#[test]
fn a_familys_children_stand_by_what_they_wait_for() {
    let ended = |id: &str, end: wire::IncarnationEnd| {
        let mut agent = fleet_entry("a", id, Phase::Idle, Some("parent"), 60);
        agent.lifecycle = wire::Lifecycle::Exited as i32;
        agent.exit = Some(end);
        listed(agent)
    };
    let mut fleet = FleetState::new();
    for msg in [
        host_entry("a", None),
        host_entry("b", None),
        fleet_row("a", "parent", Phase::Working, None, 100),
        ended(
            "finished",
            wire::IncarnationEnd::new(wire::ExitCause::Finished, None),
        ),
        fleet_row("a", "running", Phase::Working, Some("parent"), 50),
        ended(
            "failed",
            wire::IncarnationEnd::provider_exited(Some(1), None),
        ),
        ended(
            "failed-above",
            wire::IncarnationEnd::provider_exited(Some(1), None),
        ),
        fleet_row("a", "asking", Phase::NeedsYou, Some("failed-above"), 45),
        fleet_row("a", "idle", Phase::Idle, Some("parent"), 40),
        fleet_row("a", "waiting", Phase::NeedsYou, Some("parent"), 30),
    ] {
        fleet.update(msg);
    }
    let header = family_header(&fleet, b"a", b"parent").unwrap();
    let mut standings: Vec<_> = header
        .children
        .iter()
        .map(|child| (child.card.name.as_str(), child.standing))
        .collect();
    assert!(
        standings[..2]
            .iter()
            .all(|(_, standing)| *standing == ChildStanding::Waiting),
        "{standings:?}"
    );
    assert!(
        standings[4..]
            .iter()
            .all(|(_, standing)| *standing == ChildStanding::Over),
        "{standings:?}"
    );
    standings.sort_by_key(|(name, _)| *name);
    assert_eq!(
        standings,
        [
            ("failed", ChildStanding::Failed),
            // What it started waits on the person, however it ended itself.
            ("failed-above", ChildStanding::Waiting),
            ("finished", ChildStanding::Over),
            ("idle", ChildStanding::Over),
            ("running", ChildStanding::Running),
            ("waiting", ChildStanding::Waiting),
        ]
    );
    // A host that goes offline leaves what was going as it was last known.
    set_host(&mut fleet, "a", |entry| {
        reads(
            entry,
            wire::trusted::Reach::Offline(wire::Offline::default()),
        );
    });
    let header = family_header(&fleet, b"b", b"parent").unwrap();
    for child in &header.children {
        let going = matches!(child.card.name.as_str(), "running" | "waiting");
        assert_eq!(child.standing == ChildStanding::Away, going, "{child:?}");
    }
}

#[test]
fn the_fleet_places_families_by_filing_then_by_their_loudest_member_newest_first() {
    let mut fleet = FleetState::new();
    for msg in [
        fleet_row("a", "quiet", Phase::Idle, None, 900),
        fleet_row("a", "parent", Phase::Idle, None, 100),
        fleet_row("a", "child", Phase::NeedsYou, Some("parent"), 50),
        fleet_row("a", "asker", Phase::NeedsYou, None, 40),
        fleet_row("a", "busy", Phase::Working, None, 10),
    ] {
        fleet.update(msg);
    }
    // Ended without being settled, it reads as an ordinary agent.
    let mut gone = fleet_entry("a", "gone", Phase::Idle, None, 2000);
    gone.lifecycle = wire::Lifecycle::Exited as i32;
    fleet.update(listed(gone));
    let mut done = fleet_entry("a", "done", Phase::Idle, None, 3000);
    done.lifecycle = wire::Lifecycle::Exited as i32;
    done.filing = wire::Filing::Closed as i32;
    fleet.update(listed(done));
    // Pinned, it stays at the top whatever it does.
    let mut kept = fleet_entry("a", "kept", Phase::Idle, None, 1);
    kept.filing = wire::Filing::Pinned as i32;
    fleet.update(listed(kept));
    use SectionKind::*;
    let all = |_: &wire::Agent| true;
    let view = fleet_view(&fleet, b"a", &no_sessions(), &all);
    // The parent's family needs you through its child, and is ordered by
    // when the child began to: after the asker, which began later.
    assert_eq!(
        home(&view),
        vec![
            (Pinned, "kept".into()),
            (NeedsYou, "parent".into()),
            (NeedsYou, "asker".into()),
            (Live, "gone".into()),
            (Live, "quiet".into()),
            // At work, after the rest: not news until it stops.
            (Working, "busy".into()),
            (Closed, "done".into()),
        ]
    );
    assert_eq!(
        view.sections
            .iter()
            .map(|section| section.families)
            .collect::<Vec<_>>(),
        vec![1, 2, 2, 1, 1]
    );
    // Only the settled start folded.
    assert_eq!(
        view.sections
            .iter()
            .map(|section| section.folded_by_default)
            .collect::<Vec<_>>(),
        vec![false, false, false, false, true]
    );
    // The counts are of agents, folded or not: the child and the asker
    // need the person, and one agent works.
    assert_eq!((view.need_you, view.working), (2, 1));
    // The parent speaks for the child that needs you, which is not listed.
    let parent = &view.sections[1].rows[0];
    assert!(parent.member_asks);
    assert_eq!(parent.card.state, RowState::NeedsYou);
    assert_eq!(parent.second_line, SecondLine::Blank);
    assert!(!view.sections[1].rows[1].member_asks);
    // A filter keeps a family when any member matches.
    let only_child = |agent: &wire::Agent| agent.name == "child";
    let view = fleet_view(&fleet, b"a", &no_sessions(), &only_child);
    assert_eq!(home(&view), vec![(NeedsYou, "parent".into())]);
    // A filter leaves the counts whole.
    assert_eq!((view.need_you, view.working), (2, 1));
    let card = fleet_card(&fleet, b"a", b"parent").unwrap();
    assert_eq!(
        (card.attention, card.family_attention),
        (Attention::Idle, Attention::NeedsYou)
    );
    // The family still counts its two members.
    assert_eq!(card.members, 2);
    let alone = fleet_card(&fleet, b"a", b"busy").unwrap();
    assert_eq!(alone.members, 1);
    // The child's ask is not hosted in the parent's chat: the family header
    // carries its attention and how many need the person, and nothing more.
    let header = family_header(&fleet, b"a", b"parent").unwrap();
    assert_eq!(
        (header.attention, header.need_you),
        (Attention::NeedsYou, 1)
    );
    assert_eq!(
        header.children[0].card.agent,
        AgentKey {
            host: b"a".to_vec(),
            agent: b"child".to_vec()
        }
    );
    assert!(family_header(&fleet, b"a", b"quiet").is_none());
    // The child's own ask is in its own chat, so its header counts nobody.
    assert_eq!(family_header(&fleet, b"a", b"child").unwrap().need_you, 0);
    assert_eq!(
        family_header(&fleet, b"a", b"child")
            .unwrap()
            .parent
            .unwrap()
            .name,
        "parent"
    );
}

#[test]
fn a_fleet_filter_keeps_what_a_row_says_narrowed_to_a_state_or_a_host() {
    let mut fleet = FleetState::new();
    let mut asker = fleet_entry("a", "release-notes", Phase::NeedsYou, None, 30);
    asker.folder = "/src/notes".into();
    fleet.update(listed(asker));
    fleet.update(fleet_row("a", "flaky-e2e", Phase::Working, None, 20));
    fleet.update(fleet_row("b", "sensor-logger", Phase::Idle, None, 10));
    let names = |filter: FleetFilter| {
        let view = fleet_view(&fleet, b"a", &no_sessions(), &|agent| {
            filter.keeps(&fleet, b"a", agent)
        });
        home(&view)
            .into_iter()
            .map(|(_, name)| name)
            .collect::<Vec<_>>()
    };
    let words = |words: &str| FleetFilter {
        words: words.into(),
        only: None,
    };
    let only = |only: FleetOnly| FleetFilter {
        words: String::new(),
        only: Some(only),
    };
    assert_eq!(names(FleetFilter::default()).len(), 3);
    // Words match a name or a folder, without regard to case.
    assert_eq!(names(words("FLAKY")), ["flaky-e2e"]);
    assert_eq!(names(words("/src/notes")), ["release-notes"]);
    assert_eq!(
        names(words("Claude")).len(),
        3,
        "the agent's provider is matched too"
    );
    assert!(names(words("nothing like this")).is_empty());
    // A chip narrows to one state or one machine, and words narrow it more.
    assert_eq!(names(only(FleetOnly::NeedsYou)), ["release-notes"]);
    assert_eq!(names(only(FleetOnly::Working)), ["flaky-e2e"]);
    assert_eq!(
        names(only(FleetOnly::Host {
            host: b"b".to_vec().into()
        })),
        ["sensor-logger"]
    );
    let both = FleetFilter {
        words: "notes".into(),
        only: Some(FleetOnly::Working),
    };
    assert!(names(both).is_empty());
}

fn full_snapshot(
    kind: Kind,
    asks: Vec<wire::ClaudeAsk>,
    codex_asks: Vec<wire::CodexAsk>,
) -> wire::Snapshot {
    let servers = vec![
        wire::ToolServer {
            name: "ok".into(),
            status: wire::ToolServerStatus::Ready as i32,
            error: String::new(),
        },
        wire::ToolServer {
            name: "github".into(),
            status: wire::ToolServerStatus::Failed as i32,
            error: "401".into(),
        },
    ];
    let sign_in = wire::SignIn {
        state: wire::SignInState::Failed as i32,
        account: "me@example.com".into(),
        message: "Log in again".into(),
    };
    let background = wire::BackgroundJobs {
        known: true,
        jobs: vec![
            wire::BackgroundJob {
                item_key: "t1".into(),
                command: "npm run dev".into(),
                started_at_ms: 1_000,
                ..Default::default()
            },
            wire::BackgroundJob {
                item_key: "t2".into(),
                command: "cargo watch".into(),
                started_at_ms: 2_000,
                ..Default::default()
            },
        ],
    };
    let tasks = wire::TaskList {
        known: true,
        entries: vec![
            wire::TaskListEntry {
                id: "1".into(),
                subject: "Read".into(),
                status: wire::TaskListStatus::Completed as i32,
                active_form: String::new(),
            },
            wire::TaskListEntry {
                id: "2".into(),
                subject: "Update copy".into(),
                status: wire::TaskListStatus::InProgress as i32,
                active_form: "Updating the copy".into(),
            },
            wire::TaskListEntry {
                id: "3".into(),
                subject: "Test".into(),
                status: wire::TaskListStatus::Pending as i32,
                active_form: String::new(),
            },
        ],
    };
    let context = wire::ContextMeter {
        known: true,
        used_tokens: 171_000,
        window_tokens: Some(200_000),
    };
    let (body, settings) = match kind {
        Kind::Claude => (
            wire::ClaudeSnapshot {
                asks,
                tasks: Some(tasks),
                ..Default::default()
            }
            .encode_to_vec(),
            picked(Some("opus"), Some("high"), Some("default"), None),
        ),
        _ => (
            wire::CodexSnapshot {
                asks: codex_asks,
                plan: Some(tasks),
                approval_policy: Some("on-request".into()),
            }
            .encode_to_vec(),
            picked(Some("gpt"), Some("high"), None, None),
        ),
    };
    wire::Snapshot {
        sign_in: Some(sign_in),
        jobs: Some(background),
        context: Some(context),
        tool_servers: servers,
        ..with_settings(body, settings)
    }
}

fn prompt_input(kind: Kind, id: &[u8], text: &str) -> wire::Input {
    use wire::KindInput as Of;
    let prompt = wire::PromptInput {
        text: text.into(),
        attachments: vec![],
        experimental: Default::default(),
    };
    let of = match kind {
        Kind::Claude => Of::Claude(wire::ClaudeInput {
            of: Some(wire::claude_input::Of::Prompt(prompt)),
        }),
        _ => Of::Codex(wire::CodexInput {
            of: Some(wire::codex_input::Of::Prompt(prompt)),
        }),
    };
    wire::Input::new(id.to_vec(), of)
}

fn queued(id: &[u8], steer: bool, from_agent: Option<&str>) -> wire::QueuedInput {
    wire::QueuedInput {
        input_id: id.to_vec(),
        text: format!("queued {}", String::from_utf8_lossy(id)),
        steer,
        sender: from_agent.map(|name| wire::Sender {
            value: Some(wire::sender::Value::Agent(wire::AgentSender {
                name: name.into(),
                ..Default::default()
            })),
        }),
        ..Default::default()
    }
}

/// The authored story each kind's golden tells.
fn authored(kind: Kind) -> String {
    let mut out = String::new();
    let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
    // A chat's session is subscribed before anything streams to it.
    state.update(Msg::Connection(ui_state::Connection::Live));
    // An ask whose body this build cannot read: one a newer protocol added.
    let unknown = wire::ClaudeAsk {
        key: "menu-1".into(),
        ..Default::default()
    };
    let codex_question = wire::CodexAsk {
        key: "q-1".into(),
        body: Some(wire::codex_ask::Body::Question(wire::QuestionAsk {
            questions: vec![wire::Question {
                header: "Env".into(),
                question: "Which environment?".into(),
                options: vec![
                    wire::QuestionOption {
                        label: "staging (Recommended)".into(),
                        ..Default::default()
                    },
                    wire::QuestionOption {
                        label: "production".into(),
                        ..Default::default()
                    },
                ],
                allow_other: true,
                ..Default::default()
            }],
        })),
        ..Default::default()
    };
    let body = full_snapshot(kind, vec![unknown], vec![codex_question]);
    let mut show = |label: &str, state: &SessionState| {
        let _ = writeln!(out, "## {label}");
        let _ = writeln!(out, "  composer {:?}", composer(state));
        let _ = writeln!(out, "  queue {:?}", queue_rows(state));
        let _ = writeln!(out, "  underway {:?}", prompts_underway(state));
        let _ = writeln!(out, "  refused {:?}", refused_prompts(state));
        match ask_card(state) {
            Some(card) => {
                let _ = writeln!(
                    out,
                    "  ask {} {:?} body {:?}",
                    card.key, card.state, card.body
                );
                let choices: Vec<String> = card
                    .choices
                    .iter()
                    .map(|choice| {
                        format!(
                            "{:?}{}",
                            choice.outcome,
                            if choice.primary { "*" } else { "" }
                        )
                    })
                    .collect();
                let _ = writeln!(out, "    choices [{}]", choices.join(", "));
            }
            None => {
                let _ = writeln!(out, "  ask none");
            }
        }
        let _ = writeln!(out, "  overview {:?}", overview(state));
        let _ = writeln!(out, "  sign-in {:?}", sign_in(state));
    };
    state.update(snapshot_of(
        kind,
        Phase::NeedsYou,
        body.clone(),
        vec![
            queued(b"q1", false, None),
            queued(b"m1", false, Some("reviewer")),
        ],
    ));
    state.update(Msg::Entry(wire::Agent {
        status: wire::AgentStatus::in_phase(Phase::NeedsYou),
        ..agent(kind, Phase::Working)
    }));
    state.update(caught_up());
    show(
        "an ask that can't be answered here, two queued prompts, every overview fact",
        &state,
    );

    state.update(Msg::Send(prompt_input(kind, b"q2", "mine")));
    state.update(Msg::Sent(
        b"q2".to_vec(),
        ui_state::InputOutcome::Reply(wire::SendInputResponse {
            of: Some(wire::send_input_response::Of::Accepted(wire::Accepted {
                queued: true,
                repeated: false,
            })),
        }),
    ));
    let queue = vec![
        queued(b"q1", true, None),
        queued(b"m1", false, Some("reviewer")),
        queued(b"q2", false, None),
    ];
    state.update(snapshot_of(kind, Phase::NeedsYou, body.clone(), queue));
    show(
        "q1 sent now: it reads steered; my own prompt queued behind",
        &state,
    );

    state.update(Msg::Send(prompt_input(kind, b"lost", "did this land?")));
    state.update(Msg::Sent(b"lost".to_vec(), InputOutcome::Lost));
    state.update(Msg::Send(prompt_input(kind, b"nope", "rejected one")));
    state.update(Msg::Sent(
        b"nope".to_vec(),
        ui_state::InputOutcome::Reply(wire::SendInputResponse {
            of: Some(wire::send_input_response::Of::Rejected(wire::Rejected {
                refusal: wire::Refusal::Draining as i32,
                detail: None,
            })),
        }),
    ));
    state.update(Msg::Send(prompt_input(kind, b"flying", "in flight")));
    show(
        "not confirmed (resend or discard), rejected with its reason, and one in flight",
        &state,
    );

    state.update(Msg::Entry(wire::Agent {
        lifecycle: wire::Lifecycle::Exited as i32,
        exit: Some(wire::IncarnationEnd {
            cause: wire::ExitCause::Killed as i32,
            detail: None,
            ..Default::default()
        }),
        ..agent(kind, Phase::Working)
    }));
    show(
        "exited: the ask is dismissed and the composer offers Resume",
        &state,
    );

    state.update(event(session_event::Of::Detached(wire::Detached {})));
    state.update(Msg::Entry(wire::Agent {
        incarnation: 2,
        ..agent(kind, Phase::Working)
    }));
    show(
        "resumed but detached: drafting continues, sending waits",
        &state,
    );
    out
}

/// A kind's golden file, named as its fixture directory is.
fn golden_name(kind: Kind) -> String {
    kind.as_str_name()
        .trim_start_matches("KIND_")
        .to_ascii_lowercase()
}

#[test]
fn authored_view_goldens() {
    let mut failures = Vec::new();
    for kind in KINDS {
        let rendered = authored(kind);
        let path = source_tree::crate_dir!()
            .join("tests/goldens/authored")
            .join(format!("{}.golden", golden_name(kind)));
        if std::env::var("UI_VIEW_UPDATE_GOLDENS").as_deref() == Ok("1") {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &rendered).unwrap();
            continue;
        }
        match std::fs::read_to_string(&path) {
            Ok(golden) if golden == rendered => {}
            Ok(_) => failures.push(format!(
                "{} differs; rerun with UI_VIEW_UPDATE_GOLDENS=1 and review",
                path.display()
            )),
            Err(_) => failures.push(format!("{} missing", path.display())),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A resume's first prompt is sent with the resume, so it reads sending;
/// when the new incarnation holds it in its queue, the queue row alone
/// draws it.
#[test]
fn a_sent_prompt_the_queue_lists_is_drawn_once() {
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
        state.update(snapshot(kind, Phase::Starting, vec![], vec![]));
        state.update(caught_up());
        state.update(Msg::Send(prompt_input(kind, b"r1", "resumed")));
        assert_eq!(prompts_underway(&state).len(), 1, "sending until it lands");
        state.update(snapshot(
            kind,
            Phase::NeedsYou,
            vec![],
            vec![queued(b"r1", false, None)],
        ));
        assert!(prompts_underway(&state).is_empty());
        assert_eq!(queue_rows(&state).len(), 1);
    }
}

/// A refused Send now leaves the prompt queued to run at turn end: its row reads queued again with Send now still
/// offered, and nothing is left on its way. The reason is the press's reply.
#[test]
fn a_refused_send_now_leaves_the_prompt_queued() {
    let kind = Kind::Claude;
    let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
    state.update(snapshot(
        kind,
        Phase::Working,
        vec![],
        vec![queued(b"q1", false, None)],
    ));
    state.update(caught_up());
    state.update(Msg::Send(wire::Input::new(
        b"now".to_vec(),
        wire::ClaudeInput {
            of: Some(wire::claude_input::Of::SendNow(wire::SendQueuedNow {
                queued_input_id: b"q1".to_vec(),
            })),
        },
    )));
    assert!(
        queue_rows(&state)[0].steered,
        "steered while the press is in flight"
    );
    state.update(Msg::Sent(
        b"now".to_vec(),
        InputOutcome::Reply(wire::SendInputResponse {
            of: Some(wire::send_input_response::Of::Rejected(wire::Rejected {
                refusal: wire::Refusal::Unsupported as i32,
                detail: Some("the agent cannot take it now".into()),
            })),
        }),
    ));
    let rows = queue_rows(&state);
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].steered);
    assert!(rows[0].can_send_now);
    assert!(rows[0].can_withdraw);
    assert!(prompts_underway(&state).is_empty());
}

/// A sign-in problem never takes the composer away: sending is how someone
/// who signed in elsewhere tries again, and the provider's next good answer
/// clears the notice.
#[test]
fn a_sign_in_problem_leaves_the_composer_sending() {
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind, Phase::Idle), CAP);
        state.update(Msg::Connection(ui_state::Connection::Live));
        state.update(snapshot_of(
            kind,
            Phase::Idle,
            full_snapshot(kind, vec![], vec![]),
            vec![],
        ));
        state.update(caught_up());
        assert!(sign_in(&state).is_some(), "{kind:?}: no sign-in problem");
        assert_eq!(composer(&state).mode, ui_state::Composer::Send, "{kind:?}");
        assert!(state.can_send(), "{kind:?}");
    }
}

#[test]
fn unknown_renders_one_way() {
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
        state.update(snapshot(kind, Phase::Starting, vec![], vec![]));
        assert_eq!(
            overview(&state),
            app_core::card::overview::Overview::default()
        );
        assert_eq!(sign_in(&state), None);
    }
}

fn host_entry(host: &str, signed_in: Option<bool>) -> FleetMsg {
    FleetMsg::Event(Box::new(wire::InventoryEvent {
        of: Some(wire::inventory_event::Of::Host(wire::HostEntry {
            host: Some(wire::Host {
                host_id: host.as_bytes().to_vec(),
                name: host.into(),
                account_signed_in: signed_in,
                ..Default::default()
            }),
            standing: Some(wire::host_entry::Standing::Trusted(wire::Trusted {
                reach: Some(wire::trusted::Reach::Online(wire::Online::via(
                    wire::RouteKind::Unspecified,
                ))),
                current: false,
                ..Default::default()
            })),
            ..Default::default()
        })),
    }))
}

/// A trusted host's entry as reading `reach`.
fn reads(entry: &mut wire::HostEntry, reach: wire::trusted::Reach) {
    entry.standing = Some(wire::host_entry::Standing::Trusted(wire::Trusted {
        reach: Some(reach),
        current: false,
        ..Default::default()
    }));
}

fn set_host(fleet: &mut FleetState, host: &str, change: impl FnOnce(&mut wire::HostEntry)) {
    let FleetMsg::Event(mut event) = host_entry(host, None) else {
        unreachable!()
    };
    if let Some(wire::inventory_event::Of::Host(entry)) = &mut event.of {
        if let Some(known) = fleet.host(host.as_bytes()) {
            *entry = known.clone();
        }
        change(entry);
    }
    fleet.update(FleetMsg::Event(event));
}

#[test]
fn a_host_is_reached_by_its_route_or_away_for_the_plan_or_offline_for_what_this_machine_knows() {
    let mut fleet = FleetState::new();
    fleet.update(host_entry("desk", Some(true)));
    // A profile never bound to an account is not signed out.
    fleet.update(host_entry("laptop", None));
    set_host(&mut fleet, "desk", |entry| {
        reads(
            entry,
            wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Relay)),
        )
    });
    assert_eq!(
        reach(&fleet, b"laptop", b"desk"),
        Reach::Online(wire::RouteKind::Relay)
    );
    // This machine always reaches itself, and knows nothing of a host it
    // was never told about.
    assert!(reach(&fleet, b"laptop", b"laptop").online());
    assert_eq!(
        reach(&fleet, b"laptop", b"cabin"),
        Reach::Offline(Offline::Plain)
    );

    set_host(&mut fleet, "desk", |entry| {
        reads(
            entry,
            wire::trusted::Reach::Offline(wire::Offline::default()),
        )
    });
    assert_eq!(
        reach(&fleet, b"laptop", b"desk"),
        Reach::Offline(Offline::Plain)
    );
    set_host(&mut fleet, "desk", |entry| {
        reads(entry, wire::trusted::Reach::Away(wire::Away {}))
    });
    assert_eq!(reach(&fleet, b"laptop", b"desk"), Reach::Away);

    // Signed out, a host this machine does not reach is offline for that:
    // with no relay link, nothing the relay refused reads away.
    set_host(&mut fleet, "desk", |entry| {
        reads(
            entry,
            wire::trusted::Reach::Offline(wire::Offline::default()),
        )
    });
    set_host(&mut fleet, "laptop", |entry| {
        entry.host.get_or_insert_default().account_signed_in = Some(false)
    });
    assert_eq!(
        reach(&fleet, b"laptop", b"desk"),
        Reach::Offline(Offline::SignedOut)
    );
    assert!(reach(&fleet, b"laptop", b"laptop").online());
    // The desk's own sign-in says nothing about this machine.
    assert!(reach(&fleet, b"desk", b"laptop").online());
    // A host reached directly needs no account.
    set_host(&mut fleet, "desk", |entry| {
        reads(
            entry,
            wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
        )
    });
    assert_eq!(
        reach(&fleet, b"laptop", b"desk"),
        Reach::Online(wire::RouteKind::Direct)
    );

    // A host that no longer trusts this machine says so first, whatever
    // route still reaches it.
    set_host(&mut fleet, "desk", |entry| {
        reads(
            entry,
            wire::trusted::Reach::Offline(wire::Offline {
                revoked: true,
                ..Default::default()
            }),
        )
    });
    assert_eq!(
        reach(&fleet, b"laptop", b"desk"),
        Reach::Offline(Offline::Revoked)
    );
}

fn settings_of(kind: Kind, envelope: wire::Snapshot) -> SettingsView {
    settings_offering(kind, envelope, Vec::new(), Vec::new())
}

/// Settings for an agent whose fetched catalogue offers `models` and
/// `commands`, and the permissions and modes its kind's interpreter offers.
fn settings_offering(
    kind: Kind,
    envelope: wire::Snapshot,
    models: Vec<wire::OfferedModel>,
    commands: Vec<wire::OfferedCommand>,
) -> SettingsView {
    let (permissions, modes) = offered_controls(kind);
    settings_with(
        kind,
        envelope,
        wire::Catalogue {
            new_agent: None,
            models,
            commands,
            permissions,
            modes,
            skills: Vec::new(),
        },
    )
}

fn settings_with(kind: Kind, envelope: wire::Snapshot, catalogue: wire::Catalogue) -> SettingsView {
    let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
    state.set_catalogue(b"offered".to_vec(), catalogue);
    state.update(snapshot_of(
        kind,
        Phase::Idle,
        wire::Snapshot {
            catalogue: Some(b"offered".to_vec()),
            ..envelope
        },
        vec![],
    ));
    settings(&state)
}

/// What each kind's interpreter offers to set: Claude's permissions (auto
/// for the `sonnet` model only) and its planning modes, Codex's permissions and modes.
fn offered_controls(kind: Kind) -> (Vec<wire::OfferedPermission>, Vec<wire::OfferedMode>) {
    let permission = |value: &str, name: &str| wire::OfferedPermission {
        value: value.into(),
        display_name: name.into(),
        normal: value == "default",
        ..Default::default()
    };
    match kind {
        Kind::Codex => (
            vec![
                permission("read-only", "Read only"),
                permission("default", "Default"),
                permission("auto", "Auto"),
                wire::OfferedPermission {
                    never_asks: true,
                    ..permission("full-access", "Full access")
                },
            ],
            vec![
                wire::OfferedMode {
                    value: "default".into(),
                    display_name: "Default".into(),
                    normal: true,
                    ..Default::default()
                },
                wire::OfferedMode {
                    value: "plan".into(),
                    display_name: "Plan".into(),
                    plans: true,
                    not_planning: "default".into(),
                    ..Default::default()
                },
            ],
        ),
        _ => (
            vec![
                permission("default", "Ask"),
                permission("acceptEdits", "Accept edits"),
                wire::OfferedPermission {
                    models: vec!["sonnet".into()],
                    ..permission("auto", "Auto")
                },
            ],
            vec![
                wire::OfferedMode {
                    value: "default".into(),
                    display_name: "Normal".into(),
                    normal: true,
                    ..Default::default()
                },
                wire::OfferedMode {
                    value: "plan".into(),
                    display_name: "Plan".into(),
                    plans: true,
                    holds_permission: true,
                    after_permission: "acceptEdits".into(),
                    not_planning: "default".into(),
                    ..Default::default()
                },
            ],
        ),
    }
}

fn offered(value: &str, efforts: &[&str], default: Option<&str>) -> wire::OfferedModel {
    wire::OfferedModel {
        value: value.into(),
        display_name: value.to_uppercase(),
        description: String::new(),
        efforts: efforts.iter().map(|effort| (*effort).into()).collect(),
        default_effort: default.map(Into::into),
        resolved_model: format!("id-{value}"),
        default: false,
    }
}

fn command(name: &str) -> wire::OfferedCommand {
    wire::OfferedCommand {
        name: name.into(),
        ..Default::default()
    }
}

/// Claude planning reports plan as its mode and, as its
/// permission, the one it goes back to: a client shows both, plan as a
/// toggle beside the permissions.
#[test]
fn settings_mark_the_current_model_effort_and_permission() {
    let view = settings_offering(
        Kind::Claude,
        with_settings(
            vec![],
            picked(
                Some("sonnet"),
                Some("high"),
                Some("acceptEdits"),
                Some("plan"),
            ),
        ),
        vec![
            offered("default", &["low", "high"], None),
            offered("sonnet", &["low", "medium", "high"], None),
        ],
        vec![command("compact"), command("stripe:test-cards")],
    );
    let current: Vec<&str> = view
        .models
        .iter()
        .filter(|model| model.current)
        .map(|model| model.value.as_str())
        .collect();
    assert_eq!(current, ["sonnet"]);
    assert_eq!(
        view.efforts
            .iter()
            .map(|effort| (effort.value.as_str(), effort.current))
            .collect::<Vec<_>>(),
        [("low", false), ("medium", false), ("high", true)],
        "the current model's efforts"
    );
    let permissions: Vec<(&str, bool, bool)> = view
        .permissions
        .iter()
        .map(|permission| {
            (
                permission.value.as_str(),
                permission.current,
                permission.settable,
            )
        })
        .collect();
    assert_eq!(
        permissions,
        [
            ("default", false, true),
            ("acceptEdits", true, true),
            ("auto", false, true),
        ],
        "auto is settable while a model it names runs"
    );
    let modes: Vec<(&str, bool)> = view
        .modes
        .iter()
        .map(|mode| (mode.value.as_str(), mode.current))
        .collect();
    assert_eq!(modes, [("default", false), ("plan", true)]);
    assert_eq!(
        view.commands
            .iter()
            .map(|command| command.name.as_str())
            .collect::<Vec<_>>(),
        ["model", "effort", "rename", "compact", "stripe:test-cards"],
        "the client's own commands first, then the catalogue's"
    );
    assert_eq!(
        view.changeable,
        Changeability {
            model: true,
            effort: true,
            permission: true,
            mode: true,
        },
        "Claude takes a model, effort, permission and mode pick"
    );
    assert_eq!(
        setting_input(Kind::Claude, &SettingChange::Mode("plan".into()))
            .and_then(|input| input.decode_body()),
        Some(wire::KindInput::Claude(wire::ClaudeInput {
            of: Some(wire::claude_input::Of::Mode(wire::SetMode {
                value: "plan".into(),
            })),
        }))
    );
}

/// A client with one cycle control steps Claude's permissions with plan
/// among them, where Claude's own cycle puts it (after accept edits); a
/// client with a plan toggle steps plan apart. Stepping off plan names a
/// permission, which ends planning.
#[test]
fn one_cycle_steps_claudes_permissions_with_plan_among_them() {
    let view = |permission: &str, mode: &str| {
        settings_offering(
            Kind::Claude,
            with_settings(
                vec![],
                picked(Some("sonnet"), None, Some(permission), Some(mode)),
            ),
            vec![offered("sonnet", &[], None)],
            Vec::new(),
        )
    };
    let claude = Some("acceptEdits");
    let mut seen = Vec::new();
    let (mut permission, mut mode) = ("default".to_owned(), "default".to_owned());
    for _ in 0..4 {
        match cycle_step(&view(&permission, &mode), claude).expect("a step") {
            SettingChange::Permission(next) => {
                permission = next.clone();
                mode = "default".into();
                seen.push(next);
            }
            SettingChange::Mode(next) => {
                mode = next.clone();
                seen.push(next);
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(seen, ["acceptEdits", "plan", "auto", "default"]);
    assert_eq!(
        cycle_step(&view("acceptEdits", "plan"), None),
        Some(SettingChange::Mode("default".into())),
        "with plan apart, the key steps the mode"
    );
}

#[test]
fn a_reported_value_outside_the_offer_is_shown_as_current() {
    let view = settings_offering(
        Kind::Claude,
        with_settings(
            vec![],
            picked(
                Some("claude-haiku-4-5-20251001"),
                Some("max"),
                Some("dontAsk"),
                None,
            ),
        ),
        vec![offered("haiku", &[], None)],
        Vec::new(),
    );
    let last = view.models.last().unwrap();
    assert!(last.current && last.unlisted);
    assert_eq!(last.value, "claude-haiku-4-5-20251001");
    assert_eq!(
        last.display_name, "claude-haiku-4-5-20251001",
        "no name from the interpreter or the catalogue: the id"
    );
    assert!(!view.models[0].current);
    assert_eq!(view.efforts.len(), 1);
    assert!(view.efforts[0].current && view.efforts[0].unlisted);
    let permission = view.permissions.last().unwrap();
    assert_eq!(permission.value, "dontAsk");
    assert!(permission.current && permission.unlisted && !permission.settable);
    assert!(!permission.custom);
    assert_eq!(
        view.permissions
            .iter()
            .filter(|permission| permission.current)
            .count(),
        1
    );
    assert!(
        !view.permissions[2].settable,
        "auto names sonnet, and haiku runs"
    );

    let nothing = settings_of(Kind::Claude, wire::Snapshot::default());
    assert!(nothing.models.is_empty() && nothing.efforts.is_empty());
    assert!(nothing.permissions.iter().all(|mode| !mode.current));
}

#[test]
fn codex_offers_permissions_and_modes_and_settings_outside_them_read_custom() {
    let codex = |snapshot: wire::CodexSnapshot, settings: wire::AgentSettings| {
        settings_offering(
            Kind::Codex,
            with_settings(
                snapshot.encode_to_vec(),
                wire::AgentSettings {
                    model: Some("gpt-a".into()),
                    ..settings
                },
            ),
            vec![offered("gpt-a", &["low", "medium"], Some("medium"))],
            vec![command("config")],
        )
    };
    let view = codex(
        wire::CodexSnapshot {
            approval_policy: Some("never".into()),
            ..Default::default()
        },
        picked(None, None, Some("full-access"), Some("plan")),
    );
    let permissions: Vec<(&str, bool, bool)> = view
        .permissions
        .iter()
        .map(|permission| {
            (
                permission.value.as_str(),
                permission.current,
                permission.never_asks,
            )
        })
        .collect();
    assert_eq!(
        permissions,
        [
            ("read-only", false, false),
            ("default", false, false),
            ("auto", false, false),
            ("full-access", true, true),
        ]
    );
    let modes: Vec<(&str, bool)> = view
        .modes
        .iter()
        .map(|mode| (mode.value.as_str(), mode.current))
        .collect();
    assert_eq!(modes, [("default", false), ("plan", true)]);
    assert_eq!(
        view.efforts
            .iter()
            .map(|effort| (effort.value.as_str(), effort.default, effort.current))
            .collect::<Vec<_>>(),
        [("low", false, false), ("medium", true, true)],
        "no effort reported: the model's default is the one in force"
    );
    assert_eq!(
        view.commands
            .iter()
            .map(|command| command.name.as_str())
            .filter(|name| !["model", "effort", "rename"].contains(name))
            .count(),
        1,
        "a Codex skill is never filtered"
    );
    assert_eq!(
        view.changeable,
        Changeability {
            model: true,
            effort: true,
            permission: true,
            mode: true,
        }
    );

    let view = codex(
        wire::CodexSnapshot {
            approval_policy: Some("untrusted".into()),
            ..Default::default()
        },
        wire::AgentSettings::default(),
    );
    let custom = view.permissions.last().unwrap();
    assert_eq!(custom.value, "", "settings that match no name");
    assert!(custom.custom && custom.current && custom.unlisted && !custom.settable);
    assert_eq!(view.permissions.len(), 5);
    assert_eq!(
        setting_input(Kind::Codex, &SettingChange::Permission(String::new())),
        None
    );

    let unsaid = codex(
        wire::CodexSnapshot::default(),
        wire::AgentSettings::default(),
    );
    assert!(
        unsaid
            .permissions
            .iter()
            .all(|permission| !permission.current),
        "nothing reported yet is not custom"
    );
}

#[test]
fn an_offered_alias_is_marked_for_the_model_id_it_resolves_to() {
    let view = settings_offering(
        Kind::Claude,
        with_settings(vec![], picked(Some("id-sonnet"), None, None, None)),
        vec![
            offered("default", &["low", "high"], None),
            offered("sonnet", &["low", "medium", "high"], None),
        ],
        Vec::new(),
    );
    let current: Vec<(&str, bool)> = view
        .models
        .iter()
        .filter(|model| model.current)
        .map(|model| (model.value.as_str(), model.unlisted))
        .collect();
    assert_eq!(
        current,
        [("sonnet", false)],
        "the reported id marks the alias that resolves to it"
    );
}

#[test]
fn claude_picks_its_permission_and_mode_before_it_lists_models() {
    let claude = settings_of(Kind::Claude, wire::Snapshot::default());
    assert_eq!(
        claude.changeable,
        Changeability {
            permission: true,
            mode: true,
            ..Changeability::default()
        },
        "Claude picks its permission and whether it plans, and its model once it \
         lists models"
    );
}

#[test]
fn the_running_model_has_one_name_and_only_unusual_controls_are_summarised() {
    let claude = |permission: &str, mode: &str| {
        let catalogue = {
            let (permissions, modes) = offered_controls(Kind::Claude);
            wire::Catalogue {
                models: vec![offered("sonnet", &["low", "high"], Some("high"))],
                permissions,
                modes,
                ..Default::default()
            }
        };
        let mut state = SessionState::new(agent(Kind::Claude, Phase::Working), CAP);
        state.set_catalogue(b"offered".to_vec(), catalogue);
        state.update(snapshot_of(
            Kind::Claude,
            Phase::Idle,
            wire::Snapshot {
                model_name: Some("Sonnet 5".into()),
                catalogue: Some(b"offered".to_vec()),
                ..with_settings(
                    vec![],
                    picked(Some("id-sonnet"), None, Some(permission), Some(mode)),
                )
            },
            vec![],
        ));
        state
    };
    let normal = controls(&claude("default", "default"));
    assert_eq!(
        normal.model.as_deref(),
        Some("Sonnet 5"),
        "the interpreter's name"
    );
    assert_eq!(
        normal.effort.as_deref(),
        Some("high"),
        "the model's default"
    );
    assert_eq!(normal.permission, None, "the normal permission goes unsaid");
    assert_eq!(normal.mode, None, "not planning goes unsaid");
    let plan = controls(&claude("default", "plan"));
    assert_eq!(
        plan.permission, None,
        "planning under the normal permission"
    );
    assert_eq!(
        plan.mode.map(|mode| mode.display_name),
        Some("Plan".to_owned())
    );

    let custom = |snapshot: wire::CodexSnapshot, settings: wire::AgentSettings| {
        let mut state = SessionState::new(agent(Kind::Codex, Phase::Working), CAP);
        let (permissions, modes) = offered_controls(Kind::Codex);
        state.set_catalogue(
            b"offered".to_vec(),
            wire::Catalogue {
                permissions,
                modes,
                ..Default::default()
            },
        );
        state.update(snapshot_of(
            Kind::Codex,
            Phase::Idle,
            wire::Snapshot {
                catalogue: Some(b"offered".to_vec()),
                ..with_settings(snapshot.encode_to_vec(), settings)
            },
            vec![],
        ));
        controls(&state)
    };
    let codex = custom(
        wire::CodexSnapshot {
            approval_policy: Some("untrusted".into()),
            ..Default::default()
        },
        picked(None, None, None, Some("plan")),
    );
    assert!(codex.permission.is_some_and(|permission| permission.custom));
    assert_eq!(codex.mode.map(|mode| mode.value), Some("plan".to_owned()));
    let unsaid = custom(
        wire::CodexSnapshot::default(),
        picked(None, None, Some("default"), Some("default")),
    );
    assert_eq!((unsaid.permission, unsaid.mode), (None, None));

    // With no models offered yet, the interpreter's tidied name names the
    // reported one, in the list as beside the composer.
    let mut state = SessionState::new(agent(Kind::Claude, Phase::Working), CAP);
    state.update(snapshot_of(
        Kind::Claude,
        Phase::Idle,
        wire::Snapshot {
            model_name: Some("Sonnet 5".into()),
            ..with_settings(
                vec![],
                picked(Some("claude-sonnet-5"), None, Some("plan"), None),
            )
        },
        vec![],
    ));
    assert_eq!(settings(&state).models[0].display_name, "Sonnet 5");
    let claude = controls(&state);
    assert_eq!(claude.model.as_deref(), Some("Sonnet 5"));
    assert_eq!(
        claude.permission, None,
        "nothing says plan is unusual until the catalogue is held"
    );
}

/// A host's Codex catalogue: two models, a permission only the first
/// takes, and two modes.
fn new_agent_catalogue() -> wire::Catalogue {
    let permission = |value: &str, normal: bool, models: &[&str]| wire::OfferedPermission {
        value: value.into(),
        display_name: value.to_uppercase(),
        normal,
        models: models.iter().map(|model| (*model).into()).collect(),
        ..Default::default()
    };
    let (_, modes) = offered_controls(Kind::Codex);
    wire::Catalogue {
        models: vec![
            offered("astra", &["low", "high"], Some("low")),
            wire::OfferedModel {
                display_name: String::new(),
                ..offered("sol", &["low", "medium"], Some("medium"))
            },
        ],
        permissions: vec![
            permission("default", true, &[]),
            permission("auto", false, &["astra"]),
        ],
        modes,
        ..Default::default()
    }
}

#[test]
fn a_new_agent_lists_what_its_host_offers_for_the_chosen_model() {
    let catalogue = new_agent_catalogue();
    let nothing = new_agent_settings(&catalogue, &NewAgentChoices::default());
    assert_eq!(
        nothing
            .models
            .iter()
            .map(|model| (model.display_name.as_str(), model.current))
            .collect::<Vec<_>>(),
        [("ASTRA", false), ("sol", false)],
        "a model without a name reads its value"
    );
    assert!(nothing.efforts.is_empty(), "no model: no efforts");
    assert_eq!(
        nothing
            .permissions
            .iter()
            .map(|permission| permission.value.as_str())
            .collect::<Vec<_>>(),
        ["default"],
        "one naming models waits for one of them"
    );
    assert_eq!(
        nothing
            .modes
            .iter()
            .map(|mode| (mode.value.as_str(), mode.current))
            .collect::<Vec<_>>(),
        [("default", true), ("plan", false)],
        "none chosen: the normal mode is in force"
    );
    assert_eq!(
        nothing.changeable,
        Changeability {
            model: true,
            effort: false,
            permission: true,
            mode: true,
        }
    );

    let astra = new_agent_settings(
        &catalogue,
        &NewAgentChoices {
            model: Some("astra".into()),
            effort: Some("high".into()),
            permission: Some("auto".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        astra
            .efforts
            .iter()
            .map(|effort| (effort.value.as_str(), effort.current, effort.default))
            .collect::<Vec<_>>(),
        [("low", false, true), ("high", true, false)]
    );
    assert_eq!(
        astra
            .permissions
            .iter()
            .map(|permission| (permission.value.as_str(), permission.current))
            .collect::<Vec<_>>(),
        [("default", false), ("auto", true)]
    );

    let elsewhere = new_agent_settings(
        &catalogue,
        &NewAgentChoices {
            model: Some("gpt-old".into()),
            effort: Some("xhigh".into()),
            permission: Some("yolo".into()),
            mode: Some("pair".into()),
        },
    );
    let unlisted = |current: bool, unlisted: bool| current && unlisted;
    let last = elsewhere.models.last().unwrap();
    assert!(unlisted(last.current, last.unlisted) && last.display_name == "gpt-old");
    let last = elsewhere.efforts.last().unwrap();
    assert!(unlisted(last.current, last.unlisted));
    let last = elsewhere.permissions.last().unwrap();
    assert!(unlisted(last.current, last.unlisted) && !last.settable);
    let last = elsewhere.modes.last().unwrap();
    assert!(unlisted(last.current, last.unlisted));
}

#[test]
fn a_new_agents_pick_keeps_its_choices_consistent() {
    let catalogue = new_agent_catalogue();
    let pick =
        |chosen: &NewAgentChoices, pick: NewAgentPick| new_agent_pick(&catalogue, chosen, &pick);
    let chosen = NewAgentChoices {
        model: Some("astra".into()),
        effort: Some("low".into()),
        permission: Some("auto".into()),
        mode: None,
    };
    let sol = pick(&chosen, NewAgentPick::Model(Some("sol".into())));
    assert_eq!(sol.effort, None, "left to start at what sol would");
    assert_eq!(
        sol.permission.as_deref(),
        Some("default"),
        "sol does not take auto: back to the normal one"
    );
    let again = pick(&chosen, NewAgentPick::Model(Some("astra".into())));
    assert_eq!(again, chosen, "the same model changes nothing");
    let host = pick(&chosen, NewAgentPick::Model(None));
    assert_eq!(
        (host.effort, host.permission.as_deref()),
        (None, Some("default")),
        "the host's model: its default effort, a permission every model takes"
    );
    let typed = pick(&chosen, NewAgentPick::Model(Some("gpt-old".into())));
    assert_eq!(
        typed.effort.as_deref(),
        Some("low"),
        "nothing is known of a model the catalogue does not list"
    );
    let plan = pick(&chosen, NewAgentPick::Mode(Some("plan".into())));
    assert_eq!(plan.mode.as_deref(), Some("plan"));
    let normal = pick(&plan, NewAgentPick::Mode(Some("default".into())));
    assert_eq!(normal.mode, None, "the normal mode is no choice at all");
    let effort = pick(&chosen, NewAgentPick::Effort(None));
    assert_eq!(effort.effort, None);
}

#[test]
fn a_new_agent_with_nothing_picked_shows_what_it_will_start_with() {
    let catalogue = wire::Catalogue {
        new_agent: Some(wire::AgentSettings {
            model: Some("astra".into()),
            effort: Some("high".into()),
            permission: Some("auto".into()),
            ..wire::AgentSettings::default()
        }),
        ..new_agent_catalogue()
    };
    let view = new_agent_settings(&catalogue, &NewAgentChoices::default());
    assert_eq!(
        view.models
            .iter()
            .find(|model| model.current)
            .map(|model| model.value.as_str()),
        Some("astra")
    );
    assert_eq!(
        view.efforts
            .iter()
            .find(|effort| effort.current)
            .map(|effort| effort.value.as_str()),
        Some("high")
    );
    assert_eq!(
        view.permissions
            .iter()
            .find(|permission| permission.current)
            .map(|permission| permission.value.as_str()),
        Some("auto")
    );

    let on_sol = new_agent_settings(
        &catalogue,
        &NewAgentChoices {
            model: Some("sol".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        on_sol
            .efforts
            .iter()
            .find(|effort| effort.current)
            .map(|effort| effort.value.as_str()),
        Some("medium"),
        "a starting effort this model cannot take gives way to its own"
    );
    assert_eq!(
        on_sol
            .permissions
            .iter()
            .find(|permission| permission.current)
            .map(|permission| permission.value.as_str()),
        Some("default"),
        "a starting permission this model cannot take falls back to the normal permission"
    );
}

#[test]
fn picking_what_is_already_in_force_is_no_pick() {
    let catalogue = wire::Catalogue {
        new_agent: Some(wire::AgentSettings {
            model: Some("astra".into()),
            effort: Some("high".into()),
            permission: None,
            ..wire::AgentSettings::default()
        }),
        ..new_agent_catalogue()
    };
    let nothing = NewAgentChoices::default();
    let pick = |pick: NewAgentPick| new_agent_pick(&catalogue, &nothing, &pick);
    assert_eq!(pick(NewAgentPick::Model(Some("astra".into()))), nothing);
    assert_eq!(pick(NewAgentPick::Effort(Some("high".into()))), nothing);
    assert_eq!(
        pick(NewAgentPick::Model(Some("sol".into())))
            .model
            .as_deref(),
        Some("sol")
    );
}

fn tool_item(
    order: u64,
    name: &str,
    input: serde_json::Value,
    outcome: serde_json::Value,
    state: ToolState,
) -> Item {
    let class = if name == "Read" {
        ToolClass::Read
    } else {
        ToolClass::Consequential
    };
    Item {
        key: format!("k{order}"),
        order,
        revision: order,
        kind: Kind::Claude as i32,
        body: wire::ClaudeItem {
            kind: Some(wire::claude_item::Kind::Tool(wire::ClaudeToolCall {
                name: name.into(),
                input: Some(interpret::tool_input(name, "", &input, "")),
                patch: interpret::file_step(name, "", &outcome.to_string()).patch,
                state: state as i32,
                class: class as i32,
                ..Default::default()
            })),
        }
        .encode_to_vec(),
        at_ms: order as i64 * 1000,
        ..Item::default()
    }
}

/// amux keeps a file that came with a message under a code, which is where
/// the agent reads it; the step says the name the person knows.
#[test]
fn a_step_that_reads_an_attached_file_says_its_name() {
    let file = wire::Attachment {
        of: Some(wire::attachment::Of::File(wire::BlobRef {
            hash: vec![0xe3; 32],
            name: "words.txt".into(),
            ..Default::default()
        })),
        ..Default::default()
    };
    let asked = Item {
        attachments: vec![file],
        ..said(1, 1, "\u{FFFC} read this", true)
    };
    let of = |order, path: String| {
        let input = serde_json::json!({ "file_path": path });
        let done = ToolState::Succeeded;
        tool_item(order, "Read", input, serde_json::json!({}), done)
    };
    let kept = "e3".repeat(32);
    let other = "ab".repeat(32);
    let state = session_on(
        &fleet_entry("a", "h1", Phase::Idle, None, 1),
        wire::ClaudeSnapshot::default(),
        vec![
            asked,
            of(2, format!("/amux/agents/a/blobs/{kept}")),
            of(3, format!(r"C:\amux\agents\a\blobs\{kept}")),
            of(4, format!("/amux/agents/a/blobs/{other}")),
        ],
    );
    let rows = all_rows(&state);
    let read: Vec<_> = rows
        .iter()
        .filter_map(|row| match &row.kind {
            RowKind::Explore { subject, .. } => Some(subject.clone()),
            _ => None,
        })
        .collect();
    let unknown = format!("/amux/agents/a/blobs/{other}");
    assert_eq!(read, ["words.txt", "words.txt", unknown.as_str()]);
}

/// Claude edits files one after another, so one written after an edit that
/// waits for the person has not begun, and does not read as running.
#[test]
fn an_edit_behind_one_that_waits_for_the_person_waits_too() {
    use serde_json::json;
    let edit = |order| {
        let input = json!({"file_path": "a.rs", "old_string": "x", "new_string": "y"});
        tool_item(order, "Edit", input, json!({}), ToolState::Running)
    };
    let ask = wire::ClaudeAsk {
        item_key: "k2".into(),
        ..claude_permission("Edit", json!({"file_path": "a.rs"}))
    };
    let mut state = SessionState::new(agent(Kind::Claude, Phase::NeedsYou), CAP);
    let body = full_snapshot(Kind::Claude, vec![ask], vec![]);
    state.update(snapshot_of(Kind::Claude, Phase::NeedsYou, body, vec![]));
    page(&mut state, vec![edit(1), edit(2), edit(3)], true);
    state.update(caught_up());
    let rows = feed(&state, &FoldState::default()).rows;
    let phases: Vec<_> = rows.iter().filter_map(|row| row.call_phase()).collect();
    assert_eq!(
        phases,
        [CallPhase::Running, CallPhase::Asking, CallPhase::Pending]
    );
}

/// "Thought for 8s" leaves out how long the call before it took, or waited to
/// be allowed.
#[test]
fn a_thought_is_timed_from_when_the_call_before_it_was_done() {
    use wire::claude_item::Kind as Of;
    let mut called = tool_item(
        1,
        "Bash",
        serde_json::json!({"command": "ls"}),
        serde_json::json!({}),
        ToolState::Succeeded,
    );
    let mut body = wire::ClaudeItem::decode(called.body.as_slice()).unwrap();
    if let Some(Of::Tool(tool)) = &mut body.kind {
        tool.ended_at_ms = Some(24_000);
    }
    called.body = body.encode_to_vec();
    let thinking = Of::Thinking(wire::Thinking { complete: true });
    let thought = Item {
        at_ms: 26_000,
        ..claude_item(2, 2, thinking, "why")
    };
    let state = session_on(
        &agent(Kind::Claude, Phase::Working),
        wire::ClaudeSnapshot::default(),
        vec![called, thought],
    );
    let rows = feed(&state, &FoldState::default()).rows;
    let took = rows.iter().find_map(|row| match &row.kind {
        RowKind::Thinking { duration_ms, .. } => Some(*duration_ms),
        _ => None,
    });
    assert_eq!(took, Some(Some(2_000)));
}

/// A landed edit's patch head is its first lines, numbered on the side each
/// belongs to, with the count of the rest; an edit still running has none.
/// A collapsed run names its newest distinct subjects.
#[test]
fn a_landed_edit_shows_its_numbered_patch_head_and_a_run_its_newest_subjects() {
    use serde_json::json;
    let mut state = SessionState::new(agent(Kind::Claude, Phase::Working), CAP);
    let edit = json!({"file_path": "src/retry.rs", "old_string": "x", "new_string": "y"});
    let patch = json!({"structuredPatch": [{
        "oldStart": 20, "newStart": 20,
        "lines": [" fn retry() {", "-    sleep(1);", "+    sleep(delay);", "+    attempts += 1;", " }"],
    }]});
    page(
        &mut state,
        vec![
            tool_item(
                1,
                "Read",
                json!({"file_path": "src/a.rs"}),
                json!({}),
                ToolState::Succeeded,
            ),
            tool_item(
                2,
                "Read",
                json!({"file_path": "src/b.rs"}),
                json!({}),
                ToolState::Succeeded,
            ),
            tool_item(
                3,
                "Read",
                json!({"file_path": "src/c.rs"}),
                json!({}),
                ToolState::Succeeded,
            ),
            tool_item(4, "Edit", edit.clone(), patch, ToolState::Succeeded),
            tool_item(5, "Edit", edit.clone(), json!({}), ToolState::Running),
            tool_item(
                6,
                "Edit",
                edit,
                json!({"structuredPatch": [
                    {"oldStart": 2, "newStart": 2, "lines": ["+/* opened"]},
                    {"oldStart": 40, "newStart": 41, "lines": ["+fn far() {}"]},
                ]}),
                ToolState::Succeeded,
            ),
        ],
        true,
    );
    let hunks = patch_head(&state, &"k6".to_owned(), 10).unwrap().hunks;
    assert_eq!(
        hunks
            .iter()
            .map(|hunk| (hunk.start, hunk.lines.len()))
            .collect::<Vec<_>>(),
        vec![
            (Some(HunkStart { old: 2, new: 2 }), 1),
            (Some(HunkStart { old: 40, new: 41 }), 1)
        ],
        "each hunk of the patch is its own"
    );
    let head = patch_head(&state, &"k4".to_owned(), 3).expect("the landed edit has a head");
    let seen: Vec<(Option<u32>, LineKind, &str)> = head
        .lines()
        .map(|line| (line.number, line.kind, line.text.as_str()))
        .collect();
    assert_eq!(
        seen,
        vec![
            (Some(20), LineKind::Context, "fn retry() {"),
            (Some(21), LineKind::Removed, "    sleep(1);"),
            (Some(21), LineKind::Added, "    sleep(delay);"),
        ]
    );
    assert_eq!(head.more, 2);
    assert_eq!(
        patch_head(&state, &"k5".to_owned(), 3),
        None,
        "still running"
    );
    assert_eq!(patch_head(&state, &"k1".to_owned(), 3), None, "not an edit");

    // Codex's patch is a unified diff, numbered from its hunk header.
    let mut codex = SessionState::new(agent(Kind::Codex, Phase::Working), CAP);
    let change = |state: ToolState| {
        Item {
        key: "change".into(),
        order: 1,
        revision: 1,
        kind: Kind::Codex as i32,
        body: wire::CodexItem {
            kind: Some(wire::codex_item::Kind::Work(wire::Work {
                of: Some(wire::work::Of::FileChange(wire::FileChangeWork {
                    changes: vec![wire::FileChange {
                        path: "lexer.rs".into(),
                        patch: "diff --git a/lexer.rs b/lexer.rs\n--- a/lexer.rs\n+++ b/lexer.rs\n@@ -7,2 +7,2 @@\n-a\n+b\n c\n".into(),
                        ..Default::default()
                    }],
                })),
                state: state as i32,
                ..Default::default()
            })),
        }
        .encode_to_vec(),
        ..Item::default()
    }
    };
    page(&mut codex, vec![change(ToolState::Succeeded)], true);
    let head = patch_head(&codex, &"change".to_owned(), 10).unwrap();
    let seen: Vec<(Option<u32>, LineKind)> =
        head.lines().map(|line| (line.number, line.kind)).collect();
    assert_eq!(
        seen,
        vec![
            (Some(7), LineKind::Removed),
            (Some(7), LineKind::Added),
            (Some(8), LineKind::Context),
        ]
    );
    assert_eq!(head.more, 0);
}

/// Inside a hunk a removed "-- comment" reads "--- comment" and an added
/// "++ x" reads "+++ x"; they are lines of the patch, not file headers,
/// and the lines after them keep their numbers.
#[test]
fn a_patch_head_keeps_hunk_lines_that_look_like_file_headers() {
    let mut codex = SessionState::new(agent(Kind::Codex, Phase::Working), CAP);
    let patch = "diff --git a/q.sql b/q.sql\n--- a/q.sql\n+++ b/q.sql\n@@ -3,2 +3,2 @@\n--- old note\n+++ new note\n select 1;\ndiff --git a/r.sql b/r.sql\n--- a/r.sql\n+++ b/r.sql\n@@ -10 +10 @@\n-a\n+b\n";
    let change = Item {
        key: "change".into(),
        order: 1,
        revision: 1,
        kind: Kind::Codex as i32,
        body: wire::CodexItem {
            kind: Some(wire::codex_item::Kind::Work(wire::Work {
                of: Some(wire::work::Of::FileChange(wire::FileChangeWork {
                    changes: vec![wire::FileChange {
                        path: "q.sql".into(),
                        patch: patch.into(),
                        ..Default::default()
                    }],
                })),
                state: ToolState::Succeeded as i32,
                ..Default::default()
            })),
        }
        .encode_to_vec(),
        ..Item::default()
    };
    page(&mut codex, vec![change], true);
    let head = patch_head(&codex, &"change".to_owned(), 10).unwrap();
    let seen: Vec<(Option<u32>, LineKind, &str)> = head
        .lines()
        .map(|line| (line.number, line.kind, line.text.as_str()))
        .collect();
    assert_eq!(
        seen,
        vec![
            (Some(3), LineKind::Removed, "-- old note"),
            (Some(3), LineKind::Added, "++ new note"),
            (Some(4), LineKind::Context, "select 1;"),
            (Some(10), LineKind::Removed, "a"),
            (Some(10), LineKind::Added, "b"),
        ]
    );
    // The two hunks stay apart, and a head cut short counts what it left.
    let sizes = |head: &PatchHead| {
        head.hunks
            .iter()
            .map(|hunk| hunk.lines.len())
            .collect::<Vec<_>>()
    };
    assert_eq!(sizes(&head), vec![3, 2]);
    let short = patch_head(&codex, &"change".to_owned(), 4).unwrap();
    assert_eq!((sizes(&short), short.more), (vec![3, 1], 1));
}

fn claude_item(order: u64, revision: u64, kind: wire::claude_item::Kind, text: &str) -> Item {
    Item {
        key: format!("k{order}"),
        order,
        revision,
        text: text.into(),
        kind: Kind::Claude as i32,
        body: wire::ClaudeItem { kind: Some(kind) }.encode_to_vec(),
        at_ms: order as i64 * 1000,
        ..Item::default()
    }
}

fn said(order: u64, revision: u64, text: &str, complete: bool) -> Item {
    claude_item(
        order,
        revision,
        wire::claude_item::Kind::Message(wire::Text { complete }),
        text,
    )
}

/// A subagent its provider runs for the agent, still at work.
fn delegating(order: u64, revision: u64, description: &str) -> Item {
    claude_item(
        order,
        revision,
        wire::claude_item::Kind::Tool(wire::ClaudeToolCall {
            name: "Agent".into(),
            state: ToolState::Running as i32,
            class: ToolClass::Consequential as i32,
            input: Some(interpret::tool_input(
                "Agent",
                "",
                &serde_json::json!({ "description": description, "prompt": "go" }),
                "",
            )),
            ..Default::default()
        }),
        "",
    )
}

fn running(order: u64, revision: u64, command: &str) -> Item {
    claude_item(
        order,
        revision,
        wire::claude_item::Kind::Tool(wire::ClaudeToolCall {
            name: "Bash".into(),
            state: ToolState::Running as i32,
            class: ToolClass::Consequential as i32,
            input: Some(interpret::tool_input(
                "Bash",
                "",
                &serde_json::json!({ "command": command }),
                "",
            )),
            ..Default::default()
        }),
        "",
    )
}

/// A caught-up session on `entry` with a Claude snapshot and items.
fn session_on(entry: &wire::Agent, body: wire::ClaudeSnapshot, items: Vec<Item>) -> SessionState {
    let mut state = SessionState::new(entry.clone(), CAP);
    state.update(snapshot(
        Kind::Claude,
        entry.phase(),
        body.encode_to_vec(),
        vec![],
    ));
    for item in items {
        state.update(event(session_event::Of::Item(item)));
    }
    state.update(caught_up());
    state
}

/// A session whose snapshot carries `notice`, as an interpreter projects it.
fn session_saying(
    entry: &wire::Agent,
    notice: Option<wire::Notice>,
    items: Vec<Item>,
) -> SessionState {
    let mut state = SessionState::new(entry.clone(), CAP);
    state.update(event(session_event::Of::Snapshot(wire::Snapshot {
        kind: Kind::Claude as i32,
        body: wire::ClaudeSnapshot::default().encode_to_vec(),
        status: wire::AgentStatus::in_phase(entry.phase()),
        notice: notice.map(Box::new),
        ..wire::Snapshot::default()
    })));
    for item in items {
        state.update(event(session_event::Of::Item(item)));
    }
    state.update(caught_up());
    state
}

fn second_lines(view: &FleetView) -> HashMap<String, SecondLine> {
    view.sections
        .iter()
        .flat_map(|section| &section.rows)
        .map(|row| (row.card.name.clone(), row.second_line.clone()))
        .collect()
}

/// A reply that opens with an attachment (a model's `attach` tool puts the
/// element first, and the interpreter leaves its placeholder there) still
/// gives its row words to read: never the bare object-replacement character,
/// which the phone draws as an empty line and reads aloud as "￼".
#[test]
fn a_reply_opening_with_an_attachment_still_says_something_on_its_row() {
    let file = wire::Attachment {
        of: Some(wire::attachment::Of::File(wire::BlobRef {
            hash: vec![7; 32],
            name: "out.txt".into(),
            mime: "text/plain".into(),
            size: 16,
            ..Default::default()
        })),
        ..Default::default()
    };
    let reply = Item {
        attachments: vec![file],
        ..said(1, 1, "\u{FFFC}\n\nattached", true)
    };
    let state = session_on(
        &fleet_entry("a", "h1", Phase::Idle, None, 1),
        wire::ClaudeSnapshot::default(),
        vec![reply],
    );
    let said = session_line(&state)
        .last_said
        .expect("an idle agent that replied has a last line");
    assert!(
        !said.contains('\u{FFFC}') && !said.trim().is_empty(),
        "the row's line is the bare placeholder: {said:?}"
    );
}

/// A message another agent sent with an attachment draws the attachment
/// where its placeholder stands, as a person's prompt does: the row read a
/// bare object-replacement character, with no name, size or way to open it.
#[test]
fn an_agent_message_carries_its_attachments_as_chips() {
    let file = wire::Attachment {
        of: Some(wire::attachment::Of::File(wire::BlobRef {
            hash: vec![7; 32],
            name: "report.txt".into(),
            mime: "text/plain".into(),
            size: 27,
            ..Default::default()
        })),
        ..Default::default()
    };
    let message = Item {
        attachments: vec![file.clone()],
        input_id: b"envelope".to_vec(),
        ..claude_item(
            1,
            1,
            wire::claude_item::Kind::AgentMessage(wire::AgentMessage {
                from: Some(wire::Sender {
                    value: Some(wire::sender::Value::Agent(wire::AgentSender {
                        name: "cl".into(),
                        ..Default::default()
                    })),
                }),
                ..Default::default()
            }),
            "second look at this \u{FFFC}",
        )
    };
    let state = session_on(
        &fleet_entry("a", "h1", Phase::Idle, None, 1),
        wire::ClaudeSnapshot::default(),
        vec![message],
    );
    let rows = all_rows(&state);
    let RowKind::AgentMessage { text, from, .. } = &rows[0].kind else {
        panic!("{:?}", rows[0].kind);
    };
    assert_eq!(from, "cl");
    assert_eq!(
        *text,
        vec![
            ProsePart::Text(Markdown::parse("second look at this ", false)),
            ProsePart::Attachment(AttachmentView::of(&file, &[])),
        ]
    );
}

#[test]
fn each_row_says_what_its_state_calls_for() {
    let mut fleet = FleetState::new();
    fleet.update(host_entry("a", None));
    let FleetMsg::Event(mut far) = host_entry("b", None) else {
        unreachable!()
    };
    if let Some(wire::inventory_event::Of::Host(entry)) = &mut far.of {
        reads(
            entry,
            wire::trusted::Reach::Offline(wire::Offline::default()),
        );
    }
    fleet.update(FleetMsg::Event(far));
    let entry = |id: &str, phase| fleet_entry("a", id, phase, None, 1);
    let ended = |id: &str, cause: wire::ExitCause, detail: Option<&str>| wire::Agent {
        lifecycle: wire::Lifecycle::Exited as i32,
        exit: Some(wire::IncarnationEnd {
            cause: cause as i32,
            detail: detail.map(str::to_owned),
            ..Default::default()
        }),
        ..entry(id, Phase::Idle)
    };
    let mut branched = entry("idle", Phase::Idle);
    branched.status_mut().git = Some(wire::Git {
        branch: Some("fix-login".into()),
        ..Default::default()
    });
    let question = wire::Notice {
        of: Some(wire::notice::Of::Ask(wire::AskNotice {
            key: "q-1".into(),
            wants: Some(wire::ask_notice::Wants::Question(wire::QuestionWant {
                text: "Which environment?".into(),
            })),
            ..Default::default()
        })),
    };
    let blocked = |why| wire::Notice {
        of: Some(wire::notice::Of::Blocked(wire::BlockedNotice {
            why: Some(why),
        })),
    };
    let signed_out = blocked(wire::blocked_notice::Why::SignedOut(wire::Empty {}));
    let spent = blocked(wire::blocked_notice::Why::Usage(wire::UsageBlock {
        resets_at_ms: Some(9_000),
    }));
    let failed = blocked(wire::blocked_notice::Why::Failed(wire::BlockedFailed {
        message: "the connection was refused".into(),
    }));
    let rows = [
        (entry("asker", Phase::NeedsYou), Some(question), vec![]),
        (
            entry("worker", Phase::Working),
            None,
            vec![
                said(1, 1, "Running the tests.", true),
                running(2, 2, "cargo test"),
            ],
        ),
        (
            entry("delegator", Phase::Working),
            None,
            vec![
                said(1, 1, "Splitting the review in two.", true),
                delegating(2, 2, "Review the store"),
                delegating(3, 3, "Review the wire"),
            ],
        ),
        (
            branched,
            None,
            vec![said(
                1,
                1,
                "\nDone: the tests pass.\nNothing else changed.",
                true,
            )],
        ),
        (
            entry("signed-out", Phase::Idle),
            Some(signed_out),
            vec![said(1, 1, "Done.", true)],
        ),
        (entry("limited", Phase::Idle), Some(spent), vec![]),
        (
            entry("failed", Phase::Idle),
            Some(failed),
            vec![said(1, 1, "Trying the relay.", true)],
        ),
        (entry("starting", Phase::Starting), None, vec![]),
        (
            ended("finished", wire::ExitCause::Finished, None),
            None,
            vec![said(1, 1, "All done.", true)],
        ),
        (
            fleet_entry("b", "far", Phase::Working, None, 1),
            None,
            vec![running(1, 1, "make")],
        ),
    ];
    let mut lines = HashMap::new();
    for (entry, notice, items) in rows {
        let state = session_saying(&entry, notice, items);
        lines.insert(ui_state::agent_key(&entry), session_line(&state));
        fleet.update(listed(entry));
    }
    // Exited agents need no session to say why they ended.
    fleet.update(listed(ended("stopped", wire::ExitCause::Stopped, None)));
    fleet.update(listed(ended(
        "crashed",
        wire::ExitCause::ProviderExited,
        Some("exit code 1"),
    )));
    // A cause from a newer host is not a failure.
    fleet.update(listed(ended(
        "newer",
        wire::ExitCause::Unspecified,
        Some("its words"),
    )));
    fleet.update(listed(wire::Agent {
        exit: Some(wire::IncarnationEnd {
            cause: 99,
            detail: None,
            ..Default::default()
        }),
        ..ended("newer-value", wire::ExitCause::Unspecified, None)
    }));
    // A live agent whose session has not opened says nothing yet, unless
    // it is idle and its record holds what it last said.
    fleet.update(listed(entry("unopened", Phase::Idle)));
    let recorded = Some("Merged the fix.".to_owned());
    fleet.update(listed(last_said_on(
        entry("unopened-said", Phase::Idle),
        recorded.clone(),
    )));
    fleet.update(listed(last_said_on(
        entry("unopened-working", Phase::Working),
        recorded.clone(),
    )));
    // A stopped agent keeps no stream: its record says what it last said,
    // and a failure still comes first.
    fleet.update(listed(last_said_on(
        ended("settled", wire::ExitCause::Stopped, None),
        recorded.clone(),
    )));
    fleet.update(listed(last_said_on(
        ended(
            "crashed-said",
            wire::ExitCause::ProviderExited,
            Some("exit code 1"),
        ),
        recorded.clone(),
    )));
    // An exited agent's row is history: how it ended, whatever its host.
    fleet.update(listed(wire::Agent {
        lifecycle: wire::Lifecycle::Exited as i32,
        exit: Some(wire::IncarnationEnd {
            cause: wire::ExitCause::Unspecified as i32,
            detail: None,
            ..Default::default()
        }),
        ..fleet_entry("b", "far-done", Phase::Idle, None, 1)
    }));

    let view = fleet_view(&fleet, b"a", &lines, &|_| true);
    let said = second_lines(&view);
    assert_eq!(
        said["asker"],
        SecondLine::Said(wire::Said::Ask {
            key: "q-1".into(),
            wants: wire::Wants::Question {
                text: "Which environment?".into()
            },
            why: String::new(),
            more: 0
        })
    );
    let SecondLine::Step(step) = &said["worker"] else {
        panic!("a working agent shows its step: {:?}", said["worker"]);
    };
    assert_eq!(step.words, "cargo test");
    // Waiting on its subagents, an agent's row says what it last said, not
    // how its subagents stand: they are the chat's business.
    assert_eq!(
        said["delegator"],
        SecondLine::LastSaid("Splitting the review in two.".into())
    );
    assert_eq!(
        said["idle"],
        SecondLine::LastSaid("Done: the tests pass.".into())
    );
    assert_eq!(said["signed-out"], SecondLine::Said(wire::Said::SignedOut));
    assert_eq!(
        said["limited"],
        SecondLine::Said(wire::Said::UsageLimit {
            resets_at_ms: Some(9_000)
        })
    );
    assert_eq!(
        said["failed"],
        SecondLine::Said(wire::Said::Failed {
            message: "the connection was refused".into()
        })
    );
    assert_eq!(said["starting"], SecondLine::Blank);
    assert_eq!(said["unopened"], SecondLine::Blank);
    assert_eq!(
        said["unopened-said"],
        SecondLine::LastSaid("Merged the fix.".into())
    );
    assert_eq!(said["unopened-working"], SecondLine::Blank);
    assert_eq!(
        said["settled"],
        SecondLine::LastSaid("Merged the fix.".into())
    );
    assert_eq!(
        said["crashed-said"],
        SecondLine::Exited(ExitCause::Failed("Claude exited: exit code 1".into()))
    );
    assert_eq!(said["finished"], SecondLine::Exited(ExitCause::Finished));
    assert_eq!(said["stopped"], SecondLine::Exited(ExitCause::Ended));
    assert_eq!(
        said["crashed"],
        SecondLine::Exited(ExitCause::Failed("Claude exited: exit code 1".into()))
    );
    assert_eq!(said["newer"], SecondLine::Exited(ExitCause::Ended));
    assert_eq!(said["newer-value"], SecondLine::Exited(ExitCause::Ended));
    // A host out of reach leaves the row as it last was: running `make`.
    assert!(
        matches!(said["far"], SecondLine::Step(_)),
        "{:?}",
        said["far"]
    );
    assert_eq!(said["far-done"], SecondLine::Exited(ExitCause::Ended));
    let far = fleet_card(&fleet, b"a", b"far-done").unwrap();
    assert_eq!(
        (far.exit_cause, far.host_reach),
        (Some(ExitCause::Ended), Reach::Offline(Offline::Plain))
    );
    assert_eq!(
        fleet_card(&fleet, b"a", b"worker").unwrap().exit_cause,
        None
    );
    let idle = fleet_card(&fleet, b"a", b"idle").unwrap();
    assert_eq!(idle.branch.as_deref(), Some("fix-login"));
    assert_eq!(fleet_card(&fleet, b"a", b"asker").unwrap().branch, None);
}

#[test]
fn rows_hold_their_order_while_an_agent_streams() {
    let mut fleet = FleetState::new();
    let streamer = fleet_entry("a", "streamer", Phase::Working, None, 200);
    for msg in [
        fleet_row("a", "older", Phase::Idle, None, 100),
        listed(streamer.clone()),
        fleet_row("a", "newer", Phase::Idle, None, 300),
        fleet_row("a", "asker", Phase::NeedsYou, None, 50),
    ] {
        fleet.update(msg);
    }
    let key = ui_state::agent_key(&streamer);
    let mut state = session_on(&streamer, wire::ClaudeSnapshot::default(), vec![]);
    let view = |fleet: &FleetState, state: &SessionState| {
        let lines = HashMap::from([(key.clone(), session_line(state))]);
        fleet_view(fleet, b"a", &lines, &|_| true)
    };
    let before = home(&view(&fleet, &state));
    let mut steps = HashSet::new();
    let mut text = String::new();
    for n in 1..=24u64 {
        // Text streams into a message, a command starts and the next
        // message begins; the inventory re-lists the agent as it goes.
        let order = n.div_ceil(3);
        let item = if n % 3 == 0 {
            running(order * 10 + 1, n, &format!("step {n}"))
        } else {
            text.push_str(" more");
            said(order * 10, n, &text, false)
        };
        state.update(event(session_event::Of::Item(item)));
        fleet.update(listed(streamer.clone()));
        let now = view(&fleet, &state);
        assert_eq!(home(&now), before, "rows moved at step {n}");
        steps.insert(format!("{:?}", second_lines(&now)["streamer"]));
    }
    assert!(
        steps.len() > 1,
        "the streaming row's second line follows it"
    );

    // When the agent's state changes, since-when moves and so does the row.
    fleet.update(listed(wire::Agent {
        status: Some(Box::new(wire::AgentStatus {
            phase: Phase::Idle as i32,
            phase_since_ms: 400,
            ..wire::AgentStatus::default()
        })),
        ..streamer.clone()
    }));
    let after = home(&view(&fleet, &state));
    assert_eq!(after[1].1, "streamer");
}

#[test]
fn changed_files_group_by_folder_with_root_files_first() {
    use wire::{ChangedFile as Changed, FileStatus as Status, GetChangesResponse};
    let file = |path: &str, added, removed, status: Status| Changed {
        path: path.into(),
        added,
        removed,
        status: status as i32,
        language: "rust".into(),
        ..Default::default()
    };
    let answer = GetChangesResponse {
        base_branch: "origin/main".into(),
        base_commit: "abc".into(),
        files: vec![
            file("src/b.rs", 3, 1, Status::Changed),
            file("README.md", 2, 0, Status::Changed),
            file("docs/x/y.md", 0, 9, Status::Deleted),
            file("src/a.rs", 5, 0, Status::Created),
            file("Cargo.toml", 1, 1, Status::Changed),
            Changed {
                old_path: Some("src/old.rs".into()),
                ..file("src/new.rs", 0, 0, Status::Renamed)
            },
        ],
    };
    let changes = changes(&answer);
    assert_eq!(
        changes.base.as_deref(),
        Some("origin/main"),
        "the base the host used"
    );
    assert_eq!(
        changes.totals,
        ChangeTotals {
            files: 6,
            added: 11,
            removed: 11
        }
    );
    let folders: Vec<(&str, Vec<&str>)> = changes
        .folders
        .iter()
        .map(|folder| {
            let names = folder.files.iter().map(|file| file.name.as_str()).collect();
            (folder.path.as_str(), names)
        })
        .collect();
    assert_eq!(
        folders,
        vec![
            ("", vec!["Cargo.toml", "README.md"]),
            ("docs/x/", vec!["y.md"]),
            ("src/", vec!["a.rs", "b.rs", "new.rs"]),
        ]
    );
    let a = &changes.folders[2].files[0];
    assert_eq!((a.path.as_str(), a.status), ("src/a.rs", FileStatus::Added));
    assert_eq!(a.language, "rust", "the language the host named");
    assert_eq!(changes.folders[1].files[0].status, FileStatus::Deleted);
    let renamed = &changes.folders[2].files[2];
    assert_eq!(
        (renamed.status, renamed.old_path.as_deref()),
        (FileStatus::Renamed, Some("src/old.rs"))
    );
}

/// What the agent has changed is everything since its branch left its base,
/// so it still counts once it is committed; with no base to count from it is
/// the uncommitted work, and nothing changed is nothing to say.
#[test]
fn the_changes_are_counted_since_the_branch_left_its_base() {
    let totals = |files, added, removed| wire::ChangeTotals {
        files,
        added,
        removed,
    };
    let counted = |uncommitted, on_branch| {
        let mut row = agent(Kind::Codex, Phase::Working);
        row.status_mut().git = Some(wire::Git {
            uncommitted,
            on_branch,
            ..Default::default()
        });
        change_totals(&SessionState::new(row, CAP))
    };
    let (none, some) = (Some(totals(0, 0, 0)), Some(totals(6, 120, 30)));
    assert_eq!(counted(Some(totals(2, 9, 1)), some), some);
    assert_eq!(counted(none, some), some, "all of it committed");
    assert_eq!(counted(some, None), some, "no base branch");
    assert_eq!(counted(none, none), None);
    // A mode changed, or a binary file: no line of it counts.
    assert_eq!(counted(none, Some(totals(1, 0, 0))), Some(totals(1, 0, 0)));
    let outside_git = SessionState::new(agent(Kind::Codex, Phase::Working), CAP);
    assert_eq!(change_totals(&outside_git), None);
}

/// A prompt on its way stays where it was first drawn: at the feed's end
/// if the agent was idle, in the queue otherwise. While the link is down it
/// waits for the host there; after catching up, one that never showed up
/// may not have arrived and waits last in the queue for the person. One
/// its host could not take never left: it is not on its way at all but
/// refused, for the composer to take back, and nothing sends it again.
#[test]
fn prompts_on_their_way_follow_the_sending_rules() {
    let kind = Kind::Codex;
    let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
    state.update(snapshot(kind, Phase::Idle, vec![], vec![]));
    state.update(caught_up());
    state.update(Msg::Send(prompt_input(kind, b"p1", "first")));
    let underway = prompts_underway(&state);
    assert_eq!(underway.len(), 1);
    assert_eq!(underway[0].lands, Lands::Feed);
    assert_eq!(underway[0].underway, Underway::Sending { waiting: false });

    state.update(snapshot(kind, Phase::Working, vec![], vec![]));
    state.update(Msg::Send(prompt_input(kind, b"p2", "second")));
    state.update(Msg::Sent(b"p1".to_vec(), InputOutcome::Lost));
    state.update(Msg::Connection(ui_state::Connection::Reconnecting));
    let underway = prompts_underway(&state);
    assert_eq!(
        underway
            .iter()
            .map(|prompt| (prompt.input_id.as_slice(), prompt.lands, prompt.underway))
            .collect::<Vec<_>>(),
        vec![
            (&b"p1"[..], Lands::Feed, Underway::Sending { waiting: true }),
            (
                &b"p2"[..],
                Lands::Queue,
                Underway::Sending { waiting: true }
            ),
        ],
        "both wait for the host where they were first drawn"
    );

    state.update(Msg::Send(prompt_input(kind, b"p3", "third")));
    state.update(Msg::Sent(
        b"p3".to_vec(),
        InputOutcome::NotSent { detail: None },
    ));
    assert!(
        !prompts_underway(&state)
            .iter()
            .any(|prompt| prompt.input_id.as_slice() == b"p3"),
        "one its host could not take is not on its way"
    );
    assert_eq!(
        refused_prompts(&state),
        vec![RefusedPrompt {
            input_id: b"p3".to_vec().into(),
            reason: ui_state::Refusal::of(ui_state::RefusalReason::HostUnreachable),
        }],
        "one its host could not take is refused"
    );
    state.update(snapshot(kind, Phase::Working, vec![], vec![]));
    state.update(caught_up());
    let underway = prompts_underway(&state);
    assert_eq!(
        underway
            .iter()
            .map(|prompt| (prompt.input_id.as_slice(), prompt.lands, prompt.underway))
            .collect::<Vec<_>>(),
        vec![
            (
                &b"p2"[..],
                Lands::Queue,
                Underway::Sending { waiting: false }
            ),
            (&b"p1"[..], Lands::Queue, Underway::MayNotHaveArrived),
        ],
        "caught up, the refused one stays refused and the lost one may not \
         have arrived and waits last"
    );
    assert_eq!(refused_prompts(&state).len(), 1, "nothing sent it again");
}

/// A tool server's form reads once, here, for every client: its fields in
/// the order the schema writes them (not sorted), each kind with its
/// limits, the required ones, and what each holds before it is touched:
/// the schema's default, else nothing, with a toggle off.
#[test]
fn a_form_reads_its_fields_in_the_schemas_order() {
    use app_core::{FormFieldKind, FormValue, form_fields};
    let fields = form_fields(
        br#"{"type":"object","properties":{
            "title":{"type":"string","title":"Title","description":"One line","maxLength":80},
            "labels":{"type":"array","items":{"enum":["bug","ios"]},"maxItems":1,"default":["ios"]},
            "team":{"enum":["core","apps"]},
            "urgent":{"type":"boolean"},
            "estimate":{"type":"integer","default":3,"minimum":1},
            "ratio":{"type":"number"},
            "lane":{"enum":["core","apps"],"default":"apps"},
            "notify":{"type":"boolean","default":true}
        },"required":["title"]}"#,
    );
    let read: Vec<_> = fields
        .iter()
        .map(|field| {
            (
                field.name.as_str(),
                field.title.as_str(),
                field.required,
                field.kind.clone(),
                field.initial.clone(),
            )
        })
        .collect();
    let options = |all: &[&str]| all.iter().map(|o| (*o).to_owned()).collect::<Vec<_>>();
    let text = |s: &str| FormValue::Text(s.to_owned());
    assert_eq!(
        read,
        vec![
            (
                "title",
                "Title",
                true,
                FormFieldKind::Text {
                    min_length: None,
                    max_length: Some(80)
                },
                text("")
            ),
            (
                "labels",
                "labels",
                false,
                FormFieldKind::Many {
                    options: options(&["bug", "ios"]),
                    min_items: None,
                    max_items: Some(1),
                },
                FormValue::Many(vec![1])
            ),
            (
                "team",
                "team",
                false,
                FormFieldKind::Choice {
                    options: options(&["core", "apps"])
                },
                FormValue::Choice(None)
            ),
            (
                "urgent",
                "urgent",
                false,
                FormFieldKind::Toggle,
                FormValue::Toggle(false)
            ),
            (
                "estimate",
                "estimate",
                false,
                FormFieldKind::Number {
                    integer: true,
                    minimum: Some(1.0),
                    maximum: None
                },
                text("3")
            ),
            (
                "ratio",
                "ratio",
                false,
                FormFieldKind::Number {
                    integer: false,
                    minimum: None,
                    maximum: None
                },
                text("")
            ),
            (
                "lane",
                "lane",
                false,
                FormFieldKind::Choice {
                    options: options(&["core", "apps"])
                },
                FormValue::Choice(Some(1))
            ),
            (
                "notify",
                "notify",
                false,
                FormFieldKind::Toggle,
                FormValue::Toggle(true)
            ),
        ]
    );
    assert_eq!(fields[0].description, "One line");
    assert!(form_fields(b"not json").is_empty());
}

/// Whether a form can go, and what goes, is decided once for every client:
/// each field's problem, else the JSON object the schema describes, with
/// fields left empty left out and an untouched toggle sent off.
#[test]
fn a_form_is_checked_and_encoded_once_for_every_client() {
    use app_core::{FieldProblem, FormProblem, FormValue, form_fields, form_problems};
    let fields = form_fields(
        br#"{"type":"object","properties":{
            "title":{"type":"string","minLength":3,"maxLength":10},
            "team":{"enum":["core","apps"]},
            "estimate":{"type":"integer","minimum":1,"maximum":8},
            "ratio":{"type":"number"},
            "labels":{"type":"array","items":{"enum":["bug","ios","docs"]},"minItems":2,"maxItems":2},
            "urgent":{"type":"boolean"}
        },"required":["title","team","urgent"]}"#,
    );
    let text = |s: &str| FormValue::Text(s.to_owned());
    let problems = |values: &[FormValue]| {
        form_problems(&fields, values)
            .into_iter()
            .map(|FormProblem { field, problem }| (field, problem))
            .collect::<Vec<_>>()
    };
    // Untouched: the required text and choice are missing; the required
    // toggle is answered, off.
    assert_eq!(
        problems(&[]),
        vec![(0, FieldProblem::Required), (1, FieldProblem::Required)]
    );
    // Spaces alone are nothing entered.
    assert_eq!(problems(&[text("   ")])[0], (0, FieldProblem::Required));
    assert_eq!(
        problems(&[
            text("ab"),
            FormValue::Choice(Some(0)),
            text("2.5"),
            text("inf"),
            FormValue::Many(vec![0]),
        ]),
        vec![
            (0, FieldProblem::TooShort { min_length: 3 }),
            (2, FieldProblem::NotWholeNumber),
            (3, FieldProblem::NotANumber),
            (4, FieldProblem::TooFew { min_items: 2 }),
        ]
    );
    assert_eq!(
        problems(&[
            text("a much longer title"),
            FormValue::Choice(Some(0)),
            text("9"),
            text(""),
            FormValue::Many(vec![0, 1, 2]),
        ]),
        vec![
            (0, FieldProblem::TooLong { max_length: 10 }),
            (2, FieldProblem::AboveMaximum { maximum: 8.0 }),
            (4, FieldProblem::TooMany { max_items: 2 }),
        ]
    );
    assert_eq!(
        problems(&[text("flake"), FormValue::Choice(Some(1)), text("0")]),
        vec![(2, FieldProblem::BelowMinimum { minimum: 1.0 })]
    );
    // A value of another field's shape, or an option out of range, is
    // nothing entered.
    assert_eq!(
        problems(&[FormValue::Toggle(true), FormValue::Choice(Some(7))]),
        vec![(0, FieldProblem::Required), (1, FieldProblem::Required)]
    );
}

/// The answer a form sends carries the object the schema describes, and
/// is refused with the problems while any field has one.
#[test]
fn a_forms_answer_carries_the_checked_values() {
    use app_core::{FieldProblem, FormProblem, FormValue, form_answer, form_fields};
    let schema = br#"{"type":"object","properties":{
        "title":{"type":"string"},
        "team":{"enum":["core","apps"]},
        "estimate":{"type":"integer"},
        "ratio":{"type":"number"},
        "labels":{"type":"array","items":{"enum":["bug","ios","docs"]}},
        "urgent":{"type":"boolean"},
        "note":{"type":"string"}
    },"required":["title","team"]}"#;
    let card = |kind: wire::Kind| {
        let accept = wire::FormAnswer {
            action: wire::FormAction::Accept as i32,
            content_json: vec![],
        };
        AskCard {
            kind,
            key: "ask".into(),
            item_key: "item".into(),
            position: 1,
            count: 1,
            body: app_core::AskBody::Form {
                server: "linear".into(),
                message: "Details".into(),
                fields: form_fields(schema),
            },
            choices: vec![app_core::Choice {
                outcome: app_core::ChoiceOutcome::Submit,
                primary: true,
                takes_note: false,
                refuses: false,
                answer: match kind {
                    wire::Kind::Codex => app_core::Answer::Codex(wire::CodexAnswer {
                        of: Some(wire::codex_answer::Of::Form(accept)),
                        ..Default::default()
                    }),
                    _ => app_core::Answer::Claude(wire::ClaudeAnswer {
                        of: Some(wire::claude_answer::Of::Form(accept)),
                        ..Default::default()
                    }),
                },
            }],
            reply_instead: false,
            stops_turn: true,
            default_to_no: false,
            state: app_core::CardState::Open,
        }
    };
    let text = |s: &str| FormValue::Text(s.to_owned());
    let values = [
        text("  Reconnect flake "),
        FormValue::Choice(Some(1)),
        text("3"),
        text("2"),
        FormValue::Many(vec![2, 0, 2]),
    ];
    let content = |answer: app_core::Answer| {
        let form = match answer {
            app_core::Answer::Claude(wire::ClaudeAnswer {
                of: Some(wire::claude_answer::Of::Form(form)),
                ..
            })
            | app_core::Answer::Codex(wire::CodexAnswer {
                of: Some(wire::codex_answer::Of::Form(form)),
                ..
            }) => form,
            other => panic!("not a form answer: {other:?}"),
        };
        assert_eq!(form.action(), wire::FormAction::Accept);
        serde_json::from_slice::<serde_json::Value>(&form.content_json).unwrap()
    };
    for kind in [wire::Kind::Claude, wire::Kind::Codex] {
        let answer = form_answer(&card(kind), &values).unwrap().unwrap();
        assert_eq!(
            content(answer.clone()),
            serde_json::json!({
                "title": "Reconnect flake",
                "team": "apps",
                "estimate": 3,
                "ratio": 2,
                "labels": ["bug", "docs"],
                "urgent": false,
            }),
            "{kind:?}: trimmed, whole numbers whole, picks in the options' order, the untouched toggle off, the empty note left out"
        );
        let input = app_core::answer_input(&card(kind), &answer, "").unwrap();
        assert!(!input.encode_to_vec().is_empty());
    }
    assert_eq!(
        form_answer(&card(wire::Kind::Claude), &[text("Flake")]),
        Err(vec![FormProblem {
            field: 1,
            problem: FieldProblem::Required
        }])
    );
    let mut question = card(wire::Kind::Claude);
    question.body = app_core::AskBody::Question(vec![]);
    assert_eq!(form_answer(&question, &values), Ok(None), "not a form");
}

/// A Codex command whose output lost its start to the bound says so on its
/// row, so every client can say the first lines shown are not the first.
#[test]
fn a_codex_command_that_dropped_output_is_marked_trimmed() {
    let command = |order: u64, dropped: u64| Item {
        key: format!("k{order}"),
        order,
        revision: 1,
        text: "test b ... ok\n".into(),
        kind: Kind::Codex as i32,
        body: wire::CodexItem {
            kind: Some(wire::codex_item::Kind::Work(wire::Work {
                of: Some(wire::work::Of::Command(wire::CommandWork {
                    command: "cargo test".into(),
                    output_dropped_bytes: dropped,
                    ..Default::default()
                })),
                state: ToolState::Succeeded as i32,
                class: ToolClass::Consequential as i32,
                ..Default::default()
            })),
        }
        .encode_to_vec(),
        at_ms: order as i64 * 1000,
        ..Item::default()
    };
    let mut state = SessionState::new(agent(Kind::Codex, Phase::Working), CAP);
    state.update(snapshot(Kind::Codex, Phase::Idle, vec![], vec![]));
    state.update(event(session_event::Of::Item(command(1, 4096))));
    state.update(event(session_event::Of::Item(command(2, 0))));
    state.update(caught_up());
    let trimmed: Vec<bool> = all_rows(&state)
        .into_iter()
        .filter_map(|row| match row.kind {
            RowKind::Command { output_trimmed, .. } => Some(output_trimmed),
            _ => None,
        })
        .collect();
    assert_eq!(trimmed, vec![true, false]);
}

/// A read step opens the file its provider says it read, never the words
/// it is shown by: Codex reads through its shell, so those are a command,
/// and an ACP agent's can be a title.
#[test]
fn a_read_opens_the_file_its_provider_names() {
    let read = |kind: Kind, body: Vec<u8>| {
        let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
        state.update(snapshot(kind, Phase::Idle, vec![], vec![]));
        state.update(event(session_event::Of::Item(Item {
            key: "k1".into(),
            order: 1,
            revision: 1,
            kind: kind as i32,
            body,
            ..Item::default()
        })));
        state.update(caught_up());
        let row = all_rows(&state)
            .into_iter()
            .find(|row| matches!(row.kind, RowKind::Explore { .. }))
            .expect("a read step");
        row.reads.map(|file| file.path)
    };
    let codex = |command: &str, reads: &str| {
        let work = wire::Work {
            of: Some(wire::work::Of::Command(wire::CommandWork {
                command: command.into(),
                reads: reads.into(),
                ..Default::default()
            })),
            state: ToolState::Succeeded as i32,
            class: ToolClass::Read as i32,
            ..Default::default()
        };
        let item = wire::CodexItem {
            kind: Some(wire::codex_item::Kind::Work(work)),
        };
        read(Kind::Codex, item.encode_to_vec())
    };
    assert_eq!(
        codex("sed -n '1,200p' src/main.rs", "/work/src/main.rs").as_deref(),
        Some("/work/src/main.rs")
    );
    assert_eq!(codex("cat docs/a.md && cat docs/b.md", ""), None);

    let acp = |title: &str, locations: Vec<wire::AcpLocation>| {
        let item = wire::AcpItem {
            kind: Some(wire::acp_item::Kind::Tool(wire::AcpTool {
                kind: wire::AcpToolKind::Read as i32,
                title: title.into(),
                state: ToolState::Succeeded as i32,
                locations,
                ..Default::default()
            })),
        };
        read(Kind::Acp, item.encode_to_vec())
    };
    let location = wire::AcpLocation {
        path: "/work/my notes.txt".into(),
        line: None,
    };
    assert_eq!(
        acp("Reading the notes", vec![location]).as_deref(),
        Some("/work/my notes.txt")
    );
    assert_eq!(acp("Read src/main.rs", vec![]), None);

    let claude = |name: &str, input: serde_json::Value| {
        let tool = wire::ClaudeToolCall {
            name: name.into(),
            state: ToolState::Succeeded as i32,
            class: ToolClass::Read as i32,
            input: Some(interpret::tool_input(name, "", &input, "")),
            ..Default::default()
        };
        let item = wire::ClaudeItem {
            kind: Some(wire::claude_item::Kind::Tool(tool)),
        };
        read(Kind::Claude, item.encode_to_vec())
    };
    for path in [
        "/work/src/lib.rs",
        "/work/.githooks/pre-commit",
        "/work/$id.tsx",
    ] {
        let input = serde_json::json!({ "file_path": path });
        assert_eq!(claude("Read", input).as_deref(), Some(path));
    }
    let resource = serde_json::json!({"server": "docs", "uri": "docs/guide.md"});
    assert_eq!(claude("ReadMcpResourceTool", resource), None);
}

/// Each provider reports amux's own tool in its own way, and what it handed
/// it reads the same.
#[test]
fn a_request_with_a_key_reads_the_same_from_every_provider() {
    let input = serde_json::json!({
        "secrets": {
            "a": { "new": { "name": "Datadog", "description": "Reads metrics" } },
            "b": { "saved": "Hetzner" },
        },
        "method": "POST",
        "url": "https://api.example.com:8443/v1/query?x=1",
        "headers": { "Api-Key": "{{a}}" },
        "basic": { "username": "me", "password": "{{b}}" },
        "body": { "size": 2 },
    });
    let input = input.to_string().into_bytes();
    let (server, tool) = ("amux", "request_with_secret");
    let succeeded = ToolState::Succeeded as i32;
    let claude = wire::ClaudeItem {
        kind: Some(wire::claude_item::Kind::Tool(wire::ClaudeToolCall {
            server: server.into(),
            name: tool.into(),
            state: succeeded,
            input: Some(wire::ClaudeToolInput {
                of: Some(wire::claude_tool_input::Of::Other(wire::OtherToolInput {
                    json: input.clone(),
                })),
                ..Default::default()
            }),
            outcome_text: "HTTP 200 OK".into(),
            ..Default::default()
        })),
    };
    let codex = wire::CodexItem {
        kind: Some(wire::codex_item::Kind::Work(wire::Work {
            of: Some(wire::work::Of::Mcp(wire::McpToolCall {
                server: server.into(),
                tool: tool.into(),
                arguments_json: input.clone(),
                result_json: br#"{"content":[{"type":"text","text":"HTTP 200 OK"}]}"#.to_vec(),
                ..Default::default()
            })),
            state: succeeded,
            ..Default::default()
        })),
    };
    let acp = wire::AcpItem {
        kind: Some(wire::acp_item::Kind::Tool(wire::AcpTool {
            kind: wire::AcpToolKind::Fetch as i32,
            amux_tool: tool.into(),
            title: "Request with secret".into(),
            state: succeeded,
            input_json: input,
            ..Default::default()
        })),
    };
    let items = [
        (Kind::Claude, claude.encode_to_vec(), ""),
        (Kind::Codex, codex.encode_to_vec(), ""),
        (Kind::Acp, acp.encode_to_vec(), "HTTP 200 OK"),
    ];
    for (kind, body, text) in items {
        let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
        state.update(snapshot(kind, Phase::Idle, vec![], vec![]));
        state.update(event(session_event::Of::Item(Item {
            key: "k1".into(),
            order: 1,
            revision: 1,
            kind: kind as i32,
            body,
            text: text.into(),
            ..Item::default()
        })));
        state.update(caught_up());
        let asked = RowKind::Asked {
            keys: "Datadog and Hetzner".into(),
            request: "POST /v1/query?x=1".into(),
            sent: "POST https://api.example.com:8443/v1/query?x=1\nApi-Key: {{a}}\n\
                   Authorization: Basic me:{{b}}\n\n{\"size\":2}"
                .into(),
            state: CallPhase::Succeeded,
            result: "HTTP 200 OK".into(),
        };
        let rows = all_rows(&state);
        assert_eq!(rows.last().map(|row| &row.kind), Some(&asked), "{kind:?}");
    }
}

// --- an edit ask's path, relative to the agent's folder ---------------------

/// The path an open edit ask's card carries, for an agent working in `cwd`.
fn edit_ask_path(kind: Kind, cwd: &str, file: &str) -> String {
    let mut state = SessionState::new(
        wire::Agent {
            folder: cwd.into(),
            ..agent(kind, Phase::Working)
        },
        CAP,
    );
    let claude = wire::ClaudeAsk {
        key: "edit-1".into(),
        item_key: "t1".into(),
        body: Some(wire::claude_ask::Body::Permission(
            wire::ClaudePermissionAsk {
                tool_name: "Edit".into(),
                input: Some(interpret::tool_input(
                    "Edit",
                    "",
                    &serde_json::json!({
                        "file_path": file,
                        "old_string": "CURRENT",
                        "new_string": "UPDATED",
                    }),
                    "",
                )),
                ..Default::default()
            },
        )),
    };
    let codex = wire::CodexAsk {
        key: "edit-1".into(),
        item_key: "t1".into(),
        body: Some(wire::codex_ask::Body::FileChange(
            wire::FileChangeApproval {
                changes: vec![wire::FileChange {
                    path: file.into(),
                    kind: wire::FileChangeKind::Add as i32,
                    patch: "@@ -0,0 +1 @@\n+hello\n".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        )),
        ..Default::default()
    };
    state.update(snapshot_of(
        kind,
        Phase::NeedsYou,
        full_snapshot(kind, vec![claude], vec![codex]),
        vec![],
    ));
    state.update(caught_up());
    match ask_card(&state).expect("the edit ask is open").body {
        AskBody::Edit { path, .. } => path,
        other => panic!("not an edit card: {other:?}"),
    }
}

/// A file inside the agent's working folder is named relative to it, so
/// every client shows the file's name however narrow it is; a file outside
/// the folder keeps its whole path.
#[test]
fn an_edit_asks_path_is_relative_to_the_agents_folder_when_the_file_is_inside_it() {
    let cwd = "/Users/ada/.local/state/amux-qa/20261011-171536/t6/.testnet/net/desk/work";
    for kind in [Kind::Claude, Kind::Codex] {
        assert_eq!(
            edit_ask_path(kind, cwd, &format!("{cwd}/notes.txt")),
            "notes.txt",
            "{kind:?}: a file in the agent's folder is named relative to it"
        );
        assert_eq!(
            edit_ask_path(kind, cwd, &format!("{cwd}/src/lib.rs")),
            "src/lib.rs",
            "{kind:?}: a file below the agent's folder is named relative to it"
        );
        assert_eq!(
            edit_ask_path(kind, cwd, "/etc/hosts"),
            "/etc/hosts",
            "{kind:?}: a file outside the agent's folder keeps its whole path"
        );
    }
}

// Triage of QA runs 20261012-011936 and 20261012-025539: each test states
// the behaviour a finding expected and fails today.

const QA_CWD: &str = "/Users/ada/.local/state/amux-qa/20261012-025539/t1/.testnet/net/desk/work";

/// The head ask's card on a caught-up session of `kind` in `QA_CWD`.
fn card_of(kind: Kind, claude: Vec<wire::ClaudeAsk>, codex: Vec<wire::CodexAsk>) -> AskCard {
    let mut state = SessionState::new(
        wire::Agent {
            folder: QA_CWD.into(),
            ..agent(kind, Phase::Working)
        },
        CAP,
    );
    state.update(snapshot_of(
        kind,
        Phase::NeedsYou,
        full_snapshot(kind, claude, codex),
        vec![],
    ));
    state.update(caught_up());
    ask_card(&state).expect("the ask is open")
}

fn claude_permission(tool: &str, input: serde_json::Value) -> wire::ClaudeAsk {
    wire::ClaudeAsk {
        key: "ask-1".into(),
        item_key: "t1".into(),
        body: Some(wire::claude_ask::Body::Permission(
            wire::ClaudePermissionAsk {
                tool_name: tool.into(),
                input: Some(interpret::tool_input(tool, "", &input, "")),
                ..Default::default()
            },
        )),
    }
}

/// A web fetch or web search ask says what it fetches or searches for, as
/// Claude's own dialog does ("fetch content from example.com"), not the
/// tool's raw input as JSON with the URL cut off below it.
#[test]
fn a_web_fetch_or_search_ask_names_its_url_or_query_not_raw_json() {
    for (tool, input, subject) in [
        (
            "WebFetch",
            serde_json::json!({"prompt": "What is the title of this page? Return the exact contents of the <title> element, and nothing else.", "url": "https://example.com"}),
            "https://example.com",
        ),
        (
            "WebSearch",
            serde_json::json!({"query": "current Rust stable version release", "mode": "standard"}),
            "current Rust stable version release",
        ),
    ] {
        let card = card_of(Kind::Claude, vec![claude_permission(tool, input)], vec![]);
        let raw = matches!(&card.body, AskBody::Tool { arguments, .. } if arguments.trim_start().starts_with('{'));
        assert!(
            !raw && format!("{:?}", card.body).contains(subject),
            "{tool}'s ask is its raw input: {:?}",
            card.body
        );
    }
}

/// A notebook edit ask shows the cell change being approved, as Claude's
/// own dialog does; today its body is empty because the view reads only
/// Edit's and Write's field names.
#[test]
fn a_notebook_edit_ask_shows_the_cell_change() {
    let card = card_of(
        Kind::Claude,
        vec![claude_permission(
            "NotebookEdit",
            serde_json::json!({"notebook_path": format!("{QA_CWD}/n.ipynb"), "cell_id": "cell-0",
                "new_source": "print(2)", "edit_mode": "replace"}),
        )],
        vec![],
    );
    let AskBody::Edit { patch, .. } = &card.body else {
        panic!("not an edit card: {:?}", card.body);
    };
    assert!(
        format!("{patch:?}").contains("print(2)"),
        "the notebook edit's card shows no change: {patch:?}"
    );
}

/// A Codex patch that adds one file, deletes another and moves a third
/// names every file and what happens to it: the card does not read as the
/// first file holding every file's lines.
#[test]
fn a_multi_file_patch_ask_names_every_file_and_its_change() {
    let change =
        |path: &str, kind: wire::FileChangeKind, patch: &str, move_to: &str| wire::FileChange {
            path: format!("{QA_CWD}/{path}"),
            kind: kind as i32,
            patch: patch.into(),
            move_to: if move_to.is_empty() {
                String::new()
            } else {
                format!("{QA_CWD}/{move_to}")
            },
            ..Default::default()
        };
    let ask = wire::CodexAsk {
        key: "patch-1".into(),
        item_key: "t1".into(),
        body: Some(wire::codex_ask::Body::FileChange(
            wire::FileChangeApproval {
                changes: vec![
                    change("one.txt", wire::FileChangeKind::Add, "alpha\n", ""),
                    change("gone.txt", wire::FileChangeKind::Delete, "beta\n", ""),
                    change(
                        "mv.txt",
                        wire::FileChangeKind::Update,
                        "@@ -1 +1 @@\n-gamma\n+delta\n",
                        "moved.txt",
                    ),
                ],
                ..Default::default()
            },
        )),
        ..Default::default()
    };
    let card = card_of(Kind::Codex, vec![], vec![ask]);
    let shown = format!("{:?}", card.body);
    for name in ["one.txt", "gone.txt", "mv.txt", "moved.txt"] {
        assert!(
            shown.contains(name),
            "the patch card never names {name}: {shown}"
        );
    }
}

/// An edit ask's separate places in the file are hunks of their own: one
/// replacement of a Claude edit, or one hunk of a Codex patch, each, so the
/// code a client colours (`ui-code`, which colours each hunk as a fragment
/// of its own) does not read a block comment the first leaves open into the
/// next.
#[test]
fn an_edit_asks_places_are_hunks_of_their_own() {
    let path = format!("{QA_CWD}/src/lib.rs");
    let claude = card_of(
        Kind::Claude,
        vec![claude_permission(
            "MultiEdit",
            serde_json::json!({"file_path": path, "edits": [
                {"old_string": "fn a() {}", "new_string": "/* opened here"},
                {"old_string": "fn b() {}", "new_string": "fn far() {}"},
            ]}),
        )],
        vec![],
    );
    let codex = card_of(
        Kind::Codex,
        vec![],
        vec![wire::CodexAsk {
            key: "patch-1".into(),
            item_key: "t1".into(),
            body: Some(wire::codex_ask::Body::FileChange(
                wire::FileChangeApproval {
                    changes: vec![wire::FileChange {
                        path: path.clone(),
                        kind: wire::FileChangeKind::Update as i32,
                        patch: "@@ -3 +3 @@\n-fn a() {}\n+/* opened here\n@@ -40 +40 @@\n-fn b() {}\n+fn far() {}\n".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            )),
            ..Default::default()
        }],
    );
    for (who, card) in [("claude", claude), ("codex", codex)] {
        let AskBody::Edit { patch, .. } = &card.body else {
            panic!("{who}: not an edit card: {:?}", card.body);
        };
        let [file] = patch.as_slice() else {
            panic!("{who}: one file: {patch:?}");
        };
        let texts: Vec<Vec<&str>> = file
            .hunks
            .iter()
            .map(|hunk| {
                hunk.lines
                    .iter()
                    .filter(|line| line.kind == LineKind::Added)
                    .map(|line| line.text.as_str())
                    .collect()
            })
            .collect();
        assert_eq!(
            texts,
            [vec!["/* opened here"], vec!["fn far() {}"]],
            "{who}: each place is its own hunk"
        );
    }
}

/// A row's line is what the agent last said as words: markdown's link
/// syntax, backticks and emphasis are read, not shown, as the chat shows them.
#[test]
fn a_rows_last_said_line_reads_markdown_as_plain_words() {
    let state = session_on(
        &fleet_entry("a", "pl1", Phase::Idle, None, 1),
        wire::ClaudeSnapshot::default(),
        vec![said(
            1,
            1,
            &format!("Updated [README.md]({QA_CWD}/README.md) so its only line is `UPDATED`."),
            true,
        )],
    );
    let said = session_line(&state)
        .last_said
        .expect("an idle agent that replied has a last line");
    assert_eq!(
        said, "Updated README.md so its only line is UPDATED.",
        "the row shows the markdown source"
    );
}

/// The header's counts are of agents this machine can see as they are: an
/// agent on a host that is away or offline is only as it last said, so it
/// is not counted as working or needing the person.
#[test]
fn header_counts_leave_out_agents_whose_host_is_out_of_reach() {
    let mut fleet = FleetState::new();
    fleet.update(host_entry("desk", None));
    fleet.update(host_entry("laptop", None));
    set_host(&mut fleet, "laptop", |entry| {
        reads(entry, wire::trusted::Reach::Away(wire::Away {}));
    });
    fleet.update(fleet_row("desk", "here", Phase::Working, None, 1));
    fleet.update(fleet_row("laptop", "far-working", Phase::Working, None, 2));
    fleet.update(fleet_row("laptop", "far-asking", Phase::NeedsYou, None, 3));
    let view = fleet_view(&fleet, b"desk", &no_sessions(), &|_| true);
    assert_eq!(
        (view.working, view.need_you),
        (1, 0),
        "the header counts agents whose host is out of reach"
    );
    // The sections agree with the header: an agent whose host is away does
    // not wait in Needs you while the header says nobody does.
    let needs_you: usize = view
        .sections
        .iter()
        .filter(|section| section.kind == SectionKind::NeedsYou)
        .map(|section| section.rows.len())
        .sum();
    assert_eq!(
        needs_you, view.need_you as usize,
        "the header counts {} needing you and Needs you lists {needs_you}",
        view.need_you
    );
}

/// Every client's first line of a card, and its chat's header, read one
/// place: the repository's name, else the folder's, else the device's,
/// with the device after it once the fleet spans two devices. A Mac's
/// ".local" is left off, and a folder at the root names no folder.
#[test]
fn a_card_names_its_place_and_its_device_only_when_the_fleet_spans_two() {
    let mut fleet = FleetState::new();
    fleet.update(host_entry("desk.local", None));
    fleet.update(host_entry("laptop", None));
    let mut here = fleet_entry("desk.local", "here", Phase::Idle, None, 1);
    here.folder = "/Users/ada/source/amux/".into();
    fleet.update(listed(here));
    let places = |fleet: &FleetState, keep: &dyn Fn(&wire::Agent) -> bool| {
        fleet_view(fleet, b"desk.local", &no_sessions(), keep)
            .sections
            .iter()
            .flat_map(|section| &section.rows)
            .map(|row| (row.card.place.clone(), row.card.place_and_device.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        places(&fleet, &|_| true),
        [("amux".to_owned(), "amux".to_owned())]
    );
    let mut root = fleet_entry("laptop", "root", Phase::Idle, None, 2);
    root.folder = "/".into();
    fleet.update(listed(root));
    assert_eq!(
        places(&fleet, &|_| true),
        [
            ("laptop".to_owned(), "laptop".to_owned()),
            ("amux".to_owned(), "amux · desk".to_owned()),
        ]
    );
    // Whichever rows a filter leaves, and in a card read on its own.
    assert_eq!(
        places(&fleet, &|agent| agent.name == "here"),
        [("amux".to_owned(), "amux · desk".to_owned())]
    );
    let card = fleet_card(&fleet, b"desk.local", b"here").unwrap();
    assert_eq!(card.place_and_device, "amux · desk");
}

/// A family whose head's host is out of reach still speaks for a reachable
/// member that needs the person: the head's last word, an ask of its own,
/// is only as it last said, and must not hide the child's.
#[test]
fn a_reachable_childs_ask_shows_on_a_head_whose_host_is_out_of_reach() {
    let mut fleet = FleetState::new();
    fleet.update(host_entry("desk", None));
    fleet.update(host_entry("laptop", None));
    set_host(&mut fleet, "laptop", |entry| {
        reads(entry, wire::trusted::Reach::Away(wire::Away {}));
    });
    fleet.update(fleet_row("laptop", "head", Phase::NeedsYou, None, 1));
    let mut child = fleet_entry("desk", "child", Phase::NeedsYou, None, 2);
    child.parent = Some(wire::AgentRef {
        host_id: b"laptop".to_vec(),
        agent_id: b"head".to_vec(),
    });
    fleet.update(listed(child));
    let view = fleet_view(&fleet, b"desk", &no_sessions(), &|_| true);
    let head = view
        .sections
        .iter()
        .flat_map(|section| &section.rows)
        .find(|row| row.card.name == "head")
        .expect("the head's row");
    assert!(
        head.member_asks,
        "the head speaks for its reachable child's ask"
    );
    assert_eq!(
        head.card.state,
        RowState::NeedsYou,
        "the row needs the person, though the head's own host is away"
    );
    assert_eq!(view.need_you, 1, "the child is counted, the head is not");
}

/// A settled agent is put away, so the header does not count it, also in
/// the moment after the settle while it exits: its provider stopped, its
/// row reads as starting until its host records it exited. The terminal
/// manage-agent journey drew "1 working" over a fleet with nothing working
/// when its settled screen caught that moment (nova, 2026-11-26).
#[test]
fn header_counts_leave_out_an_agent_settled_while_it_exits() {
    let mut fleet = FleetState::new();
    fleet.update(fleet_row("a", "busy", Phase::Working, None, 1));
    let mut leaving = fleet_entry("a", "leaving", Phase::Starting, None, 2);
    leaving.filing = wire::Filing::Closed as i32;
    fleet.update(listed(leaving));
    let mut asking = fleet_entry("a", "asking", Phase::NeedsYou, None, 3);
    asking.filing = wire::Filing::Closed as i32;
    fleet.update(listed(asking));
    let view = fleet_view(&fleet, b"a", &no_sessions(), &|_| true);
    assert_eq!(
        (view.working, view.need_you),
        (1, 0),
        "the header counts settled agents"
    );
}

/// A step that edits a file inside the agent's folder names it relative to
/// the folder, as its ask does since round one; the whole absolute path,
/// cut at 80 columns, hides the file's name.
#[test]
fn a_file_step_inside_the_agents_folder_is_named_relative_to_it() {
    let mut state = SessionState::new(
        wire::Agent {
            folder: QA_CWD.into(),
            ..agent(Kind::Claude, Phase::Working)
        },
        CAP,
    );
    state.update(snapshot(
        Kind::Claude,
        Phase::Idle,
        wire::ClaudeSnapshot::default().encode_to_vec(),
        vec![],
    ));
    state.update(event(session_event::Of::Item(tool_item(
        1,
        "Write",
        serde_json::json!({"file_path": format!("{QA_CWD}/notes.txt"), "content": "a\nb\nc\n"}),
        serde_json::json!({}),
        ToolState::Succeeded,
    ))));
    state.update(caught_up());
    let paths: Vec<String> = all_rows(&state)
        .into_iter()
        .filter_map(|row| match row.kind {
            RowKind::FileChange { files, .. } => Some(files[0].path.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        paths,
        vec!["notes.txt".to_owned()],
        "the step names the file by its whole path"
    );
}

/// An agent that exited mid-step never ran the step on: its row is drawn
/// ended, not "Running" under the exit marker.
#[test]
fn an_exited_agents_unfinished_step_is_not_drawn_running() {
    let mut state = SessionState::new(
        wire::Agent {
            lifecycle: wire::Lifecycle::Exited as i32,
            exit: Some(wire::IncarnationEnd {
                cause: wire::ExitCause::Stopped as i32,
                detail: None,
                ..Default::default()
            }),
            ..agent(Kind::Claude, Phase::Working)
        },
        CAP,
    );
    state.update(snapshot(
        Kind::Claude,
        Phase::Working,
        wire::ClaudeSnapshot::default().encode_to_vec(),
        vec![],
    ));
    state.update(event(session_event::Of::Item(running(
        1,
        1,
        "python3 -c 'import time; time.sleep(40)'",
    ))));
    state.update(caught_up());
    let phases: Vec<CallPhase> = all_rows(&state)
        .iter()
        .filter_map(Row::call_phase)
        .collect();
    assert!(
        !phases.contains(&CallPhase::Running),
        "a stopped agent's step is still drawn running: {phases:?}"
    );
}

/// A failed read or search says why it failed, and a fetch what it got, as
/// Claude's own view does; an explore row carries only its verb and subject.
#[test]
fn an_explore_step_keeps_its_failure_reason_and_its_result() {
    let mut state = SessionState::new(agent(Kind::Claude, Phase::Working), CAP);
    state.update(snapshot(
        Kind::Claude,
        Phase::Idle,
        wire::ClaudeSnapshot::default().encode_to_vec(),
        vec![],
    ));
    let mut search = tool_item(
        1,
        "Grep",
        serde_json::json!({"pattern": "needle"}),
        serde_json::json!({}),
        ToolState::Failed,
    );
    let mut fetch = tool_item(
        2,
        "WebFetch",
        serde_json::json!({"url": "https://example.com", "prompt": "title?"}),
        serde_json::json!({}),
        ToolState::Succeeded,
    );
    for (item, class, outcome) in [
        (
            &mut search,
            ToolClass::Search,
            "Error: No such tool available: Grep.",
        ),
        (&mut fetch, ToolClass::Fetch, "Received 577 bytes (200 OK)"),
    ] {
        let mut body = wire::ClaudeItem::decode(item.body.as_slice()).unwrap();
        if let Some(wire::claude_item::Kind::Tool(tool)) = &mut body.kind {
            tool.class = class as i32;
            tool.outcome_text = outcome.into();
        }
        item.body = body.encode_to_vec();
    }
    state.update(event(session_event::Of::Item(search)));
    state.update(event(session_event::Of::Item(fetch)));
    state.update(caught_up());
    let rows = format!("{:?}", all_rows(&state));
    for outcome in ["No such tool available", "Received 577 bytes"] {
        assert!(
            rows.contains(outcome),
            "the explore rows drop {outcome:?}: {rows}"
        );
    }
}

/// A command's output as a terminal shows it: colour codes are not text,
/// and the words after a carriage return are kept, where the phone drew
/// `[31mRED[0m` and cut `aaa\rbbb` to `aaa…`.
#[test]
fn command_output_keeps_no_colour_codes_and_loses_no_words_after_a_return() {
    let mut state = SessionState::new(agent(Kind::Claude, Phase::Working), CAP);
    state.update(snapshot(
        Kind::Claude,
        Phase::Idle,
        wire::ClaudeSnapshot::default().encode_to_vec(),
        vec![],
    ));
    let mut item = running(1, 1, "printf");
    let mut body = wire::ClaudeItem::decode(item.body.as_slice()).unwrap();
    if let Some(wire::claude_item::Kind::Tool(tool)) = &mut body.kind {
        tool.state = ToolState::Succeeded as i32;
        tool.outcome_text = "\u{1b}[31mRED\u{1b}[0m TAB\naaa\rbbb\nline 1\n".into();
    }
    item.body = body.encode_to_vec();
    state.update(event(session_event::Of::Item(item)));
    state.update(caught_up());
    let output: Vec<String> = all_rows(&state)
        .into_iter()
        .filter_map(|row| match row.kind {
            RowKind::Command { output_tail, .. } => Some(output_tail),
            _ => None,
        })
        .flatten()
        .collect();
    let shown = output.join("\n");
    assert!(
        !shown.contains('\u{1b}') && !shown.contains("[31m") && shown.contains("bbb"),
        "the output's lines carry terminal codes or lose the words after a return: {output:?}"
    );
}

// Phase two of the same triage: behaviour settled since, each test failing
// today for the reason its finding gives.

/// A Codex session in `QA_CWD`, caught up, with these items.
fn codex_session(phase: Phase, items: Vec<Item>) -> SessionState {
    let mut state = SessionState::new(
        wire::Agent {
            folder: QA_CWD.into(),
            status: wire::AgentStatus::in_phase(phase),
            ..agent(Kind::Codex, Phase::Working)
        },
        CAP,
    );
    state.update(snapshot(Kind::Codex, phase, vec![], vec![]));
    for item in items {
        state.update(event(session_event::Of::Item(item)));
    }
    state.update(caught_up());
    state
}

fn codex_item(order: u64, kind: wire::codex_item::Kind) -> Item {
    Item {
        key: format!("k{order}"),
        order,
        revision: 1,
        kind: Kind::Codex as i32,
        body: wire::CodexItem { kind: Some(kind) }.encode_to_vec(),
        at_ms: order as i64 * 1000,
        ..Item::default()
    }
}

/// A patch refused in Codex's own view fails without writing its file, as
/// QA recorded on Codex 0.162 ("Failed to apply patch"). Its step does not
/// say the file was created.
#[test]
fn a_patch_that_failed_does_not_say_it_created_its_file() {
    let patch = codex_item(
        1,
        wire::codex_item::Kind::Work(wire::Work {
            of: Some(wire::work::Of::FileChange(wire::FileChangeWork {
                changes: vec![wire::FileChange {
                    path: format!("{QA_CWD}/second.txt"),
                    kind: wire::FileChangeKind::Add as i32,
                    patch: "second\n".into(),
                    ..Default::default()
                }],
            })),
            state: ToolState::Failed as i32,
            class: ToolClass::Consequential as i32,
            ..Default::default()
        }),
    );
    let state = codex_session(Phase::Idle, vec![patch]);
    let rows: Vec<String> = all_rows(&state)
        .into_iter()
        .filter(|row| matches!(row.kind, RowKind::FileChange { .. }))
        .map(|row| format!("{:?}", row.kind))
        .collect();
    assert!(
        !rows.is_empty() && rows.iter().all(|row| !row.contains("Created")),
        "the failed patch's step reads as a created file: {rows:?}"
    );
}

/// Right-to-left and other direction controls in a name are shown as
/// visible marks or removed: an attached `invoice\u{202E}fdp.exe` must not
/// read as `invoiceexe.pdf`, on an agent's row or anywhere its name goes.
#[test]
fn direction_controls_in_names_are_not_drawn_as_direction_changes() {
    let bidi = |text: &str| {
        text.chars().any(|c| {
            matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
        })
    };
    let file = wire::Attachment {
        of: Some(wire::attachment::Of::File(wire::BlobRef {
            hash: vec![7; 32],
            name: "invoice\u{202E}fdp.exe".into(),
            mime: "application/octet-stream".into(),
            size: 16,
            ..Default::default()
        })),
        ..Default::default()
    };
    let reply = Item {
        attachments: vec![file],
        ..said(1, 1, "\u{FFFC}", true)
    };
    let state = session_on(
        &fleet_entry("a", "h1", Phase::Idle, None, 1),
        wire::ClaudeSnapshot::default(),
        vec![reply],
    );
    let said = session_line(&state).last_said.unwrap_or_default();

    let mut fleet = FleetState::new();
    fleet.update(host_entry("a", None));
    fleet.update(listed(wire::Agent {
        name: "build\u{202E}gol".into(),
        ..fleet_entry("a", "named", Phase::Idle, None, 1)
    }));
    let view = fleet_view(&fleet, b"a", &no_sessions(), &|_| true);
    let names: Vec<String> = view
        .sections
        .iter()
        .flat_map(|section| &section.rows)
        .map(|row| row.card.name.clone())
        .collect();
    assert!(
        !bidi(&said) && !names.iter().any(|name| bidi(name)),
        "a direction control is drawn as one: row line {said:?}, names {names:?}"
    );
}

/// A working Codex agent's row names the command it runs, even once Codex
/// has written a reasoning item after it, rather than saying "Working"
/// twice.
#[test]
fn a_working_codex_row_names_its_command_past_a_reasoning_item() {
    let command = codex_item(
        1,
        wire::codex_item::Kind::Work(wire::Work {
            of: Some(wire::work::Of::Command(wire::CommandWork {
                command: "cargo watch".into(),
                ..Default::default()
            })),
            state: ToolState::Running as i32,
            class: ToolClass::Consequential as i32,
            ..Default::default()
        }),
    );
    let reasoning = codex_item(
        2,
        wire::codex_item::Kind::Reasoning(wire::Reasoning {
            complete: true,
            summary: vec!["Waiting for the build".into()],
        }),
    );
    let state = codex_session(Phase::Working, vec![command, reasoning]);
    let step = session_line(&state).step;
    assert!(
        step.as_ref()
            .map(|line| line.words.as_str())
            .is_some_and(|said| said.contains("cargo watch")),
        "the row does not name the running command: {step:?}"
    );
}

/// A host that unpaired this machine no longer trusts it and will not
/// come back on its own: its agents' rows say so, not that the host is
/// away, which reads as something to wait out.
#[test]
fn agents_on_a_host_that_no_longer_trusts_this_machine_do_not_read_away() {
    let mut fleet = FleetState::new();
    fleet.update(host_entry("desk", None));
    fleet.update(host_entry("laptop", None));
    set_host(&mut fleet, "laptop", |entry| {
        reads(
            entry,
            wire::trusted::Reach::Offline(wire::Offline {
                revoked: true,
                ..Default::default()
            }),
        );
    });
    fleet.update(fleet_row("laptop", "far", Phase::Working, None, 1));
    let view = fleet_view(&fleet, b"desk", &no_sessions(), &|_| true);
    let said = second_lines(&view);
    assert_eq!(
        said["far"],
        SecondLine::HostRevoked,
        "the agent of a host that revoked this machine says so"
    );
}

fn known_host(entry: wire::HostEntry) -> FleetMsg {
    FleetMsg::Event(Box::new(wire::InventoryEvent {
        of: Some(wire::inventory_event::Of::Host(entry)),
    }))
}

/// Each device's name, place and line, in the list's order.
fn device_list(
    fleet: &FleetState,
    dialling: &HashSet<Vec<u8>>,
) -> Vec<(String, DevicePlace, DeviceLine)> {
    devices(fleet, b"phone", dialling)
        .into_iter()
        .map(|device| (device.entry.name().to_owned(), device.place, device.line))
        .collect()
}

fn offline(change: impl FnOnce(&mut wire::Offline)) -> wire::trusted::Reach {
    let mut offline = wire::Offline::default();
    change(&mut offline);
    wire::trusted::Reach::Offline(offline)
}

fn candidate(id: &str, change: impl FnOnce(&mut wire::Candidate)) -> wire::HostEntry {
    let mut entry = wire::HostEntry::candidate_host(id, id, vec![]);
    let Some(wire::host_entry::Standing::Candidate(candidate)) = &mut entry.standing else {
        unreachable!()
    };
    change(candidate);
    entry
}

/// The list has this machine first, then the paired devices nearest first,
/// then the ones ready to pair, then the ignored, by name within each; and
/// each says in one line how it stands with this machine.
#[test]
fn the_device_list_places_and_words_every_device_once() {
    use wire::trusted::Reach as Trusted;
    let online = |route: wire::RouteKind| Trusted::Online(wire::Online::via(route));
    let relay = wire::Host {
        host_id: b"relay".to_vec(),
        capabilities: Some(wire::HostCapabilities {
            cloud_relay: true,
            ..wire::HostCapabilities::default()
        }),
        ..Default::default()
    };
    let studio = wire::Host {
        host_id: b"studio".to_vec(),
        name: "Studio".into(),
        ..Default::default()
    };
    let mut introduced = wire::HostEntry::trusted_host("nova", "nova", offline(|_| {}));
    if let Some(wire::host_entry::Standing::Trusted(trusted)) = &mut introduced.standing {
        trusted.last_seen_ms = None;
    }
    let nearby = vec!["192.168.1.9:4000".to_owned()];
    let mut fleet = FleetState::new();
    for entry in [
        wire::HostEntry::trusted_host("phone", "Phone", Trusted::Here(wire::Here {})),
        wire::HostEntry::trusted_host("zed", "zed", offline(|_| {})),
        wire::HostEntry::trusted_host("gone", "gone", offline(|offline| offline.revoked = true)),
        introduced,
        wire::HostEntry::trusted_host("cabin", "cabin", Trusted::Away(wire::Away {})),
        wire::HostEntry::trusted_host("studio", "Studio", online(wire::RouteKind::Relay)),
        wire::HostEntry::trusted_host("box", "box", online(wire::RouteKind::Ssh)),
        wire::HostEntry::trusted_host("vps", "vps", online(wire::RouteKind::Direct)),
        wire::HostEntry::trusted_host("desk", "desk", online(wire::RouteKind::Local)),
        wire::HostEntry::trusted_host("attic", "Attic", online(wire::RouteKind::Local)),
        wire::HostEntry::trusted_host("new", "new", online(wire::RouteKind::Unspecified)),
        // On this network too: the account is what tells it from a
        // stranger's machine of the same name.
        candidate("mine", |candidate| {
            candidate.addrs = nearby.clone();
            candidate.announced_by = vec![studio.clone(), relay.clone()];
        }),
        candidate("den", |candidate| candidate.addrs = nearby.clone()),
        candidate("nas", |candidate| candidate.announced_by = vec![studio]),
        candidate("far", |candidate| {
            candidate.announced_by = vec![relay];
            candidate.needs_pro = true;
        }),
        candidate("cafe", |candidate| candidate.ignored = true),
        candidate("work", |candidate| {
            candidate.addrs = nearby;
            candidate.ignored = true;
        }),
    ] {
        fleet.update(known_host(entry));
    }
    use DevicePlace::{Ignored, Paired, Ready, ThisDevice};
    let expected = [
        ("Phone", ThisDevice, DeviceLine::ThisDevice),
        ("Attic", Paired, DeviceLine::Local),
        ("desk", Paired, DeviceLine::Local),
        ("vps", Paired, DeviceLine::Direct),
        ("box", Paired, DeviceLine::Ssh),
        ("Studio", Paired, DeviceLine::Relayed),
        ("new", Paired, DeviceLine::Online),
        ("cabin", Paired, DeviceLine::Away),
        ("gone", Paired, DeviceLine::Unpaired),
        ("nova", Paired, DeviceLine::NotYet),
        ("zed", Paired, DeviceLine::Offline),
        ("mine", Ready, DeviceLine::OnAccount),
        ("den", Ready, DeviceLine::Nearby),
        (
            "nas",
            Ready,
            DeviceLine::Through {
                name: "Studio".into(),
            },
        ),
        ("far", Ready, DeviceLine::NeedsPro),
        ("work", Ignored, DeviceLine::Nearby),
        ("cafe", Ignored, DeviceLine::NotAround),
    ];
    assert_eq!(
        device_list(&fleet, &HashSet::new()),
        expected.map(|(name, place, line)| (name.to_owned(), place, line))
    );
}

/// A host the phone is still dialling after coming back to the foreground
/// reads Connecting and lists after the reachable hosts, ahead of away and
/// offline ones, so it does not jump up the list when it answers. Only a
/// host out of reach for no known reason is still being dialled: one that
/// answered reads its route, and one whose dial failed, that unpaired this
/// phone, or that the relay will not carry to, reads as before.
#[test]
fn a_device_still_being_dialled_lists_with_the_reachable_ones() {
    use wire::trusted::Reach as Trusted;
    let mut fleet = FleetState::new();
    for entry in [
        wire::HostEntry::trusted_host("phone", "Phone", Trusted::Here(wire::Here {})),
        wire::HostEntry::trusted_host("attic", "attic", offline(|_| {})),
        wire::HostEntry::trusted_host("zed", "zed", offline(|_| {})),
        wire::HostEntry::trusted_host(
            "barn",
            "barn",
            offline(|offline| offline.last_dial_error = Some("connection refused".into())),
        ),
        wire::HostEntry::trusted_host("gone", "gone", offline(|offline| offline.revoked = true)),
        wire::HostEntry::trusted_host("cabin", "cabin", Trusted::Away(wire::Away {})),
        wire::HostEntry::trusted_host(
            "studio",
            "studio",
            Trusted::Online(wire::Online::via(wire::RouteKind::Relay)),
        ),
    ] {
        fleet.update(known_host(entry));
    }
    let dialling: HashSet<Vec<u8>> = ["attic", "barn", "gone", "cabin", "studio"]
        .into_iter()
        .map(|host| host.as_bytes().to_vec())
        .collect();
    let lines: Vec<(String, DeviceLine)> = device_list(&fleet, &dialling)
        .into_iter()
        .map(|(name, _, line)| (name, line))
        .collect();
    assert_eq!(
        lines,
        [
            ("Phone", DeviceLine::ThisDevice),
            ("attic", DeviceLine::Connecting),
            ("studio", DeviceLine::Relayed),
            ("cabin", DeviceLine::Away),
            ("barn", DeviceLine::Offline),
            ("gone", DeviceLine::Unpaired),
            ("zed", DeviceLine::Offline),
        ]
        .map(|(name, line)| (name.to_owned(), line))
    );
}

#[test]
fn a_day_reads_as_today_yesterday_or_its_date() {
    let now: jiff::Zoned = "2026-12-12T09:00[Europe/Paris]".parse().unwrap();
    let said = |at: &str| {
        let at: jiff::Zoned = format!("{at}[Europe/Paris]").parse().unwrap();
        day_words(at.timestamp().as_millisecond(), &now).unwrap()
    };
    assert_eq!(said("2026-12-12T00:01"), "today");
    assert_eq!(said("2026-12-11T23:59"), "yesterday");
    assert_eq!(said("2026-11-06T12:00"), "6 Nov");
    assert_eq!(said("2025-12-31T12:00"), "31 Dec 2025");
}

/// A row's state is read in one order: a kind this build cannot read, then
/// how an agent ended (a failure whatever its filing, else settled when the
/// person settled it), then its host out of reach, above needing the person,
/// then what the agent is doing.
#[test]
fn a_rows_state_is_read_in_one_order() {
    let mut fleet = FleetState::new();
    fleet.update(host_entry("desk", None));
    fleet.update(host_entry("laptop", None));
    fleet.update(host_entry("cabin", None));
    set_host(&mut fleet, "laptop", |entry| {
        reads(entry, wire::trusted::Reach::Away(wire::Away {}));
    });
    set_host(&mut fleet, "cabin", |entry| {
        reads(
            entry,
            wire::trusted::Reach::Offline(wire::Offline {
                revoked: true,
                ..Default::default()
            }),
        );
    });
    let ended = |host: &str, id: &str, cause: wire::ExitCause, filing: wire::Filing| wire::Agent {
        lifecycle: wire::Lifecycle::Exited as i32,
        filing: filing as i32,
        exit: Some(wire::IncarnationEnd {
            cause: cause as i32,
            ..Default::default()
        }),
        ..fleet_entry(host, id, Phase::Idle, None, 1)
    };
    let mut unknown = fleet_entry("desk", "unknown", Phase::NeedsYou, None, 1);
    unknown.kind = Kind::Unspecified as i32;
    for agent in [
        unknown,
        fleet_entry("desk", "asking", Phase::NeedsYou, None, 1),
        fleet_entry("desk", "busy", Phase::Working, None, 1),
        fleet_entry("desk", "booting", Phase::Starting, None, 1),
        fleet_entry("desk", "resting", Phase::Idle, None, 1),
        fleet_entry("laptop", "far-asking", Phase::NeedsYou, None, 1),
        fleet_entry("cabin", "unpaired", Phase::Working, None, 1),
        ended(
            "desk",
            "finished",
            wire::ExitCause::Finished,
            wire::Filing::Open,
        ),
        ended(
            "desk",
            "settled",
            wire::ExitCause::Finished,
            wire::Filing::Closed,
        ),
        ended(
            "cabin",
            "stopped",
            wire::ExitCause::Stopped,
            wire::Filing::Open,
        ),
        ended(
            "desk",
            "crashed",
            wire::ExitCause::ProviderExited,
            wire::Filing::Closed,
        ),
    ] {
        fleet.update(listed(agent));
    }
    let state = |host: &str, id: &str| {
        let card = fleet_card(&fleet, b"desk", id.as_bytes()).unwrap();
        assert_eq!(card.agent.host, host.as_bytes());
        card.state
    };
    assert_eq!(state("desk", "unknown"), RowState::Unsupported);
    assert_eq!(state("desk", "asking"), RowState::NeedsYou);
    assert_eq!(state("desk", "busy"), RowState::Working);
    assert_eq!(state("desk", "booting"), RowState::Starting);
    assert_eq!(state("desk", "resting"), RowState::Idle);
    assert_eq!(state("laptop", "far-asking"), RowState::HostAway);
    assert_eq!(state("cabin", "unpaired"), RowState::HostOffline);
    assert_eq!(
        state("desk", "finished"),
        RowState::Exited(ExitCause::Finished)
    );
    assert_eq!(state("desk", "settled"), RowState::Settled);
    // An agent that ended is history, whatever its host does now.
    assert_eq!(
        state("cabin", "stopped"),
        RowState::Exited(ExitCause::Ended)
    );
    // A failure says so, settled or not.
    assert!(matches!(
        state("desk", "crashed"),
        RowState::Exited(ExitCause::Failed(_))
    ));
}

/// Codex's "don't ask again" on a patch approval covers the files in the
/// patch, as Codex's own view says ("for these files"); the next patch
/// asks again. The choice names those files rather than promising the
/// whole session.
#[test]
fn codexs_dont_ask_again_on_a_patch_names_the_files_it_covers() {
    let ask = wire::CodexAsk {
        key: "patch-1".into(),
        item_key: "t1".into(),
        body: Some(wire::codex_ask::Body::FileChange(
            wire::FileChangeApproval {
                changes: vec![wire::FileChange {
                    path: format!("{QA_CWD}/old.txt"),
                    kind: wire::FileChangeKind::Update as i32,
                    patch: "@@ -1 +1 @@\n-a\n+b\n".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        )),
        decisions: vec![
            wire::CodexDecision::Approve as i32,
            wire::CodexDecision::ApproveSession as i32,
            wire::CodexDecision::Deny as i32,
        ],
    };
    let card = card_of(Kind::Codex, vec![], vec![ask]);
    let outcomes: Vec<String> = card
        .choices
        .iter()
        .map(|choice| format!("{:?}", choice.outcome))
        .collect();
    assert!(
        !outcomes.iter().any(|outcome| outcome == "AllowForSession")
            && outcomes.iter().any(|outcome| outcome.contains("old.txt")),
        "the patch's don't-ask-again choice promises the session, not these files: {outcomes:?}"
    );
}

/// Codex's "always" on a tool server's call is saved in the person's Codex
/// config, so the choice says it holds in every project from now on, for
/// that tool.
#[test]
fn codexs_always_on_a_tool_call_reads_as_every_project() {
    let ask = wire::CodexAsk {
        key: "mcp-1".into(),
        item_key: "call-1".into(),
        body: Some(wire::codex_ask::Body::McpTool(wire::McpToolApproval {
            server: "docs".into(),
            tool: "search".into(),
            ..Default::default()
        })),
        decisions: vec![
            wire::CodexDecision::Approve as i32,
            wire::CodexDecision::ApproveAlways as i32,
            wire::CodexDecision::Deny as i32,
        ],
    };
    let card = card_of(Kind::Codex, vec![], vec![ask]);
    let outcomes: Vec<String> = card
        .choices
        .iter()
        .map(|choice| format!("{:?}", choice.outcome))
        .collect();
    assert!(
        outcomes
            .iter()
            .any(|outcome| outcome.contains("AllowAlways")
                && outcome.contains("search")
                && outcome.contains("User")),
        "no every-project choice for the tool: {outcomes:?}"
    );
}

// --- the client's own commands: /model, /effort and /rename run in the
// client, are listed once for every kind, and win over a provider's
// command of the same name.

/// How many times each name appears in the settings' command list.
fn command_counts(view: &SettingsView) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for command in &view.commands {
        *counts.entry(command.name.clone()).or_default() += 1;
    }
    counts
}

/// A command as the provider lists it, told apart from the client's own.
fn providers_command(name: &str) -> wire::OfferedCommand {
    wire::OfferedCommand {
        name: name.into(),
        description: "the provider's own".into(),
        ..Default::default()
    }
}

/// Every kind whose catalogue offers more than one model, with efforts,
/// lists /model, /effort and /rename once each, the client's entry taking
/// the place of a provider's of the same name (Claude lists all
/// three itself).
#[test]
fn the_clients_own_commands_are_listed_once_for_every_kind() {
    let models = || {
        vec![
            offered("opus", &["low", "high"], Some("high")),
            offered("sonnet", &["low", "high"], Some("low")),
        ]
    };
    for (kind, provider) in [
        (
            Kind::Claude,
            vec![
                providers_command("model"),
                providers_command("effort"),
                providers_command("rename"),
                providers_command("compact"),
            ],
        ),
        (Kind::Codex, vec![providers_command("compact")]),
    ] {
        let view = settings_offering(kind, wire::Snapshot::default(), models(), provider);
        let counts = command_counts(&view);
        let clients: Vec<(&str, usize, bool)> = ["model", "effort", "rename"]
            .into_iter()
            .map(|name| {
                let providers = view.commands.iter().any(|command| {
                    command.name == name && command.description == "the provider's own"
                });
                (name, counts.get(name).copied().unwrap_or(0), providers)
            })
            .collect();
        assert_eq!(
            clients,
            vec![
                ("model", 1, false),
                ("effort", 1, false),
                ("rename", 1, false)
            ],
            "{kind:?}: (command, times listed, the provider's entry kept)"
        );
    }
}

/// With one model offered and no efforts, there is nothing to pick: /model
/// and /effort are not listed, and /rename still is.
#[test]
fn model_and_effort_are_listed_only_when_there_is_a_choice() {
    for kind in [Kind::Claude, Kind::Codex] {
        let view = settings_offering(
            kind,
            wire::Snapshot::default(),
            vec![offered("opus", &[], None)],
            vec![],
        );
        let counts = command_counts(&view);
        let listed: Vec<(&str, usize)> = ["model", "effort", "rename"]
            .into_iter()
            .map(|name| (name, counts.get(name).copied().unwrap_or(0)))
            .collect();
        assert_eq!(
            listed,
            vec![("model", 0), ("effort", 0), ("rename", 1)],
            "{kind:?}: (command, times listed)"
        );
    }
}

/// Codex's list is the commands amux runs for it, its skills, and the
/// client's own; nothing it would refuse (`/status`, `/new`).
#[test]
fn codexs_commands_are_amuxs_table_its_skills_and_the_clients_own() {
    let catalogue = ["compact", "clear", "review", "init", "plan", "autopilot"]
        .into_iter()
        .map(command)
        .collect();
    let view = settings_offering(
        Kind::Codex,
        wire::Snapshot::default(),
        vec![
            offered("gpt-6", &["low", "high"], Some("low")),
            offered("gpt-6-mini", &["low"], Some("low")),
        ],
        catalogue,
    );
    let mut names: Vec<&str> = view
        .commands
        .iter()
        .map(|command| command.name.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec![
            "autopilot",
            "clear",
            "compact",
            "effort",
            "init",
            "model",
            "plan",
            "rename",
            "review"
        ],
        "Codex's command list"
    );
}

/// A command's time is how long it ran, not how long it waited for the
/// person to allow it: from when it started running, where Claude says,
/// else from when its step was written.
#[test]
fn a_steps_time_leaves_out_the_wait_for_approval() {
    let mut state = SessionState::new(agent(Kind::Claude, Phase::Working), CAP);
    state.update(snapshot(
        Kind::Claude,
        Phase::Idle,
        wire::ClaudeSnapshot::default().encode_to_vec(),
        vec![],
    ));
    // Asked at 1s, allowed and started at 38s, done at 40s; the second
    // says nothing of when it started, so it runs from its item's time.
    for (order, started_at_ms) in [(1, Some(38_000)), (2, None)] {
        let mut item = running(order, 1, "curl -s https://example.com");
        let mut body = wire::ClaudeItem::decode(item.body.as_slice()).unwrap();
        if let Some(wire::claude_item::Kind::Tool(tool)) = &mut body.kind {
            tool.state = ToolState::Succeeded as i32;
            tool.started_at_ms = started_at_ms;
            tool.ended_at_ms = Some(item.at_ms + 39_000);
        }
        item.body = body.encode_to_vec();
        state.update(event(session_event::Of::Item(item)));
    }
    state.update(caught_up());
    let times: Vec<Option<i64>> = all_rows(&state)
        .into_iter()
        .filter_map(|row| match row.kind {
            RowKind::Command { duration_ms, .. } => Some(duration_ms),
            _ => None,
        })
        .collect();
    assert_eq!(times, vec![Some(2_000), Some(39_000)]);
}

/// A chat whose host went out of reach mid-turn shows no working clock:
/// the turn may have ended there long ago, and "Working · 1m 18s" kept
/// counting beside a header that said the host is away.
#[test]
fn a_chat_whose_host_is_away_counts_no_working_time() {
    let mut state = SessionState::new(agent(Kind::Codex, Phase::Working), CAP);
    state.update(event(session_event::Of::Snapshot(wire::Snapshot {
        kind: Kind::Codex as i32,
        status: wire::AgentStatus::in_phase(Phase::Working),
        ..wire::Snapshot::default()
    })));
    state.update(caught_up());
    assert!(
        composer(&state).activity.is_some(),
        "a working agent on a reachable host shows its clock"
    );
    state.update(event(session_event::Of::Detached(wire::Detached {})));
    assert_eq!(composer(&state).activity, None);
}

fn session_offering(kind: Kind, catalogue: wire::Catalogue) -> SessionState {
    let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
    state.set_catalogue(b"offered".to_vec(), catalogue);
    state.update(event(session_event::Of::Snapshot(wire::Snapshot {
        kind: kind as i32,
        status: wire::AgentStatus::in_phase(Phase::Idle),
        catalogue: Some(b"offered".to_vec()),
        ..wire::Snapshot::default()
    })));
    state
}

fn offered_skill(name: &str) -> wire::OfferedSkill {
    wire::OfferedSkill {
        name: name.into(),
        ..Default::default()
    }
}

/// Each kind's catalogue is typed as that agent reads it: Claude's whole
/// list as "/name" at the start of a message; Codex's commands the same,
/// and its skills as "$name" anywhere. The phone's picker shows and inserts
/// what this says.
#[test]
fn each_kinds_catalogue_is_typed_the_way_its_agent_reads_it() {
    let triggers = |view: &SettingsView| -> Vec<(String, String, bool)> {
        view.commands
            .iter()
            .map(|command| {
                (
                    command.name.clone(),
                    command.sigil.clone(),
                    command.anywhere,
                )
            })
            .collect()
    };
    let codex = settings(&session_offering(
        Kind::Codex,
        wire::Catalogue {
            commands: vec![providers_command("compact")],
            skills: vec![offered_skill("lint")],
            ..Default::default()
        },
    ));
    let codex = triggers(&codex);
    assert!(
        codex.contains(&("compact".into(), "/".into(), false)),
        "{codex:?}"
    );
    assert!(
        codex.contains(&("lint".into(), "$".into(), true)),
        "{codex:?}"
    );
    let claude = settings(&session_offering(
        Kind::Claude,
        wire::Catalogue {
            commands: vec![providers_command("compact"), providers_command("lint")],
            ..Default::default()
        },
    ));
    assert!(
        triggers(&claude)
            .iter()
            .all(|(_, sigil, anywhere)| sigil == "/" && !anywhere),
        "{:?}",
        triggers(&claude)
    );
}

/// A Codex skill typed after a slash is refused in the composer with the
/// mention Codex reads.
#[test]
fn a_codex_skill_after_a_slash_is_refused_with_its_mention() {
    let state = session_offering(
        Kind::Codex,
        wire::Catalogue {
            commands: vec![providers_command("compact")],
            skills: vec![offered_skill("lint")],
            ..Default::default()
        },
    );
    match app_core::slash(&state, "/lint") {
        Slash::Refused { hint, .. } => assert_eq!(hint.as_deref(), Some("$lint")),
        other => panic!("not refused: {other:?}"),
    }
}

fn command_list(commands: &[&str], skills: &[&str]) -> Vec<CommandView> {
    let view = |name: &&str, sigil: &str, anywhere: bool| CommandView {
        name: (*name).into(),
        description: String::new(),
        argument_hint: String::new(),
        source: String::new(),
        sigil: sigil.into(),
        anywhere,
    };
    commands
        .iter()
        .map(|name| view(name, "/", false))
        .chain(skills.iter().map(|name| view(name, "$", true)))
        .collect()
}

fn matched(commands: &[CommandView], draft: &str) -> Vec<String> {
    command_matches(commands, draft)
        .into_iter()
        .map(|found| found.command.name)
        .collect()
}

/// A draft that is one "/word" lists the commands whose names start with
/// it, ignoring case and a plugin's namespace, in the agent's order; a
/// pick makes the command the whole draft.
#[test]
fn a_leading_slash_word_lists_the_commands_it_starts() {
    let commands = command_list(
        &[
            "clear",
            "compact",
            "context",
            "code-review:review",
            "documents:documents",
        ],
        &[],
    );
    assert_eq!(
        matched(&commands, "/c"),
        ["clear", "compact", "context", "code-review:review"]
    );
    assert_eq!(matched(&commands, "/Doc"), ["documents:documents"]);
    assert_eq!(matched(&commands, "/rev"), ["code-review:review"]);
    for draft in ["/compact now", "please /c", "c", "/a/b", ""] {
        assert!(matched(&commands, draft).is_empty(), "{draft:?}");
    }
    let picked = command_matches(&commands, "/comp");
    assert_eq!(picked[0].picked, "/compact ");
    assert!(command_matches(&commands, &picked[0].picked).is_empty());
}

#[test]
fn a_command_typed_in_full_comes_before_a_longer_one_of_its_name() {
    let commands = command_list(&["review-pr", "review"], &[]);
    assert_eq!(matched(&commands, "/rev"), ["review-pr", "review"]);
    assert_eq!(matched(&commands, "/Review"), ["review", "review-pr"]);
}

/// A Codex skill is offered after a "$" that starts the draft or follows a
/// space, and a pick puts its mention in place of the word being typed;
/// it is never a slash command.
#[test]
fn a_skill_mention_matches_anywhere_and_is_picked_in_place() {
    let commands = command_list(&["compact"], &["autopilot", "documents:documents"]);
    assert!(matched(&commands, "/auto").is_empty());
    assert_eq!(matched(&commands, "/comp"), ["compact"]);
    assert_eq!(matched(&commands, "$doc"), ["documents:documents"]);
    for draft in ["$comp", "$auto now", "costs$auto"] {
        assert!(matched(&commands, draft).is_empty(), "{draft:?}");
    }
    let picked = command_matches(&commands, "please use $auto");
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].picked, "please use $autopilot ");
    assert!(command_matches(&commands, &picked[0].picked).is_empty());
}

/// A paste joins the draft as a text attachment from eight lines or a
/// thousand characters; a last line break ends a line.
#[test]
fn a_long_paste_is_an_attachment_and_a_short_one_words() {
    let lines = |count: usize| "line\n".repeat(count);
    assert!(!pastes_as_attachment(&lines(PASTE_LINES - 1)));
    assert!(pastes_as_attachment(&lines(PASTE_LINES)));
    assert!(pastes_as_attachment(&"line\r\n".repeat(PASTE_LINES)));
    assert!(!pastes_as_attachment(&"x".repeat(PASTE_CHARS - 1)));
    assert!(pastes_as_attachment(&"x".repeat(PASTE_CHARS)));
    assert!(!pastes_as_attachment("two\nlines"));
}

/// Each background job says whether the person can stop it alone: Claude
/// and Codex stop one job by its key, and a job the provider gave no key
/// cannot be named. A stop sent reads
/// stopping; a refused one carries the provider's words and is offered again.
#[test]
fn a_job_offers_its_own_stop_by_its_key() {
    use app_core::JobStop;
    let job = |key: &str, stopping: bool, stop_error: &str| wire::BackgroundJob {
        command: format!("job {key}"),
        key: key.into(),
        stopping,
        stop_error: stop_error.into(),
        ..Default::default()
    };
    let jobs = wire::BackgroundJobs {
        known: true,
        jobs: vec![
            job("b1", false, ""),
            job("b2", true, ""),
            job("b3", false, "not running"),
            job("", false, ""),
        ],
    };
    let stops = |kind: Kind| {
        let mut state = SessionState::new(agent(kind, Phase::Working), CAP);
        state.update(snapshot_of(
            kind,
            Phase::Idle,
            wire::Snapshot {
                jobs: Some(jobs.clone()),
                ..wire::Snapshot::default()
            },
            vec![],
        ));
        overview(&state)
            .jobs
            .into_iter()
            .map(|row| row.stop)
            .collect::<Vec<_>>()
    };
    let offered = vec![
        JobStop::Offered { key: "b1".into() },
        JobStop::Stopping,
        JobStop::Refused {
            key: "b3".into(),
            error: "not running".into(),
        },
        JobStop::Unavailable,
    ];
    assert_eq!(stops(Kind::Claude), offered);
    assert_eq!(stops(Kind::Codex), offered);
}

#[test]
fn a_terminals_output_is_a_card_with_its_last_rows_in_colour() {
    use wire::{
        TerminalCapture, TerminalColor, TerminalRow, TerminalRun, TerminalStyle, terminal_color,
    };
    let capture = TerminalCapture {
        command: "cargo test".into(),
        exit_code: Some(101),
        duration_ms: Some(42_000),
        cwd: "/w/amux".into(),
        tail: vec![TerminalRow {
            runs: vec![
                TerminalRun {
                    text: "result: ".into(),
                    ..Default::default()
                },
                TerminalRun {
                    text: "FAILED".into(),
                    style: 7,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
        styles: vec![TerminalStyle {
            id: 7,
            fg: Some(TerminalColor {
                of: Some(terminal_color::Of::Palette(1)),
            }),
            ..Default::default()
        }],
    };
    let mut attachment = wire::Attachment {
        of: Some(wire::attachment::Of::Text(wire::InlineText {
            name: "cargo-output.txt".into(),
            text: "$ cargo test\nresult: FAILED\n".into(),
        })),
        ..Default::default()
    };
    let plain = AttachmentView::of(&attachment, &[]);
    assert!(matches!(plain, AttachmentView::Text { .. }), "{plain:?}");

    attachment.terminal_capture = Some(capture);
    let AttachmentView::Terminal(card) = AttachmentView::of(&attachment, &[]) else {
        panic!("not a card");
    };
    assert_eq!(
        (card.command.as_str(), card.exit_code),
        ("cargo test", Some(101))
    );
    assert!(card.text.is_some_and(|text| text.ends_with("FAILED\n")));
    let row = &card.tail[0];
    assert_eq!(row[1].text, "FAILED");
    assert_eq!(
        (row[1].column, row[1].fg),
        (8, TerminalInk::Palette { index: 1 })
    );
}

/// A catalogue of models by (value, display name), with `default` marked
/// as the provider's own.
fn models_listed(models: &[(&str, &str)], default: &str) -> wire::Catalogue {
    wire::Catalogue {
        models: models
            .iter()
            .map(|(value, name)| wire::OfferedModel {
                value: (*value).into(),
                display_name: (*name).into(),
                default: *value == default,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

/// The models a new agent offers up front: neither older nor current-only.
fn up_front(view: &SettingsView) -> Vec<&str> {
    view.models
        .iter()
        .filter(|model| !model.older)
        .map(|model| model.display_name.as_str())
        .collect()
}

/// Each provider lists every version it still serves; only the newest of
/// each line is offered up front, the others marked older, read from the
/// lists the providers really give.
#[test]
fn only_the_newest_model_of_each_line_is_offered_up_front() {
    let claude = models_listed(
        &[
            ("opus", "Opus 5.5"),
            ("fable", "Fable 5.2"),
            ("sonnet", "Sonnet 5.5"),
            ("haiku", "Haiku 5.5"),
            ("claude-fable-5-1", "Fable 5.1"),
            ("claude-haiku-4-5-20251001", "Haiku 4.5"),
            ("claude-sonnet-5", "Sonnet 5"),
            ("claude-opus-5", "Opus 5"),
            ("claude-fable-5", "Fable 5"),
            ("claude-opus-4-8", "Opus 4.8"),
            ("claude-opus-4-7", "Opus 4.7"),
            ("claude-opus-4-6", "Opus 4.6"),
            ("claude-sonnet-4-6", "Sonnet 4.6"),
        ],
        "fable",
    );
    let view = new_agent_settings(&claude, &NewAgentChoices::default());
    assert_eq!(
        up_front(&view),
        ["Opus 5.5", "Fable 5.2", "Sonnet 5.5", "Haiku 5.5"]
    );
    let defaults: Vec<&str> = view
        .models
        .iter()
        .filter(|model| model.default)
        .map(|model| model.value.as_str())
        .collect();
    assert_eq!(defaults, ["fable"]);

    let codex = models_listed(
        &[
            ("gpt-6.2-sol", "GPT-6.2-Sol"),
            ("gpt-6.2-astra", "GPT-6.2-Astra"),
            ("gpt-6.1-terra", "GPT-6.1 Terra"),
            ("gpt-6.1-sol", "GPT-6.1-Sol"),
            ("gpt-6-astra", "GPT-6-Astra"),
            ("gpt-6-sol", "GPT-6-Sol"),
            ("gpt-6-luna", "GPT-6-Luna"),
            ("gpt-5.6-luna", "GPT-5.6-Luna"),
        ],
        "gpt-6.2-sol",
    );
    assert_eq!(
        up_front(&new_agent_settings(&codex, &NewAgentChoices::default())),
        [
            "GPT-6.2-Sol",
            "GPT-6.2-Astra",
            "GPT-6.1 Terra",
            "GPT-6-Luna"
        ]
    );

    let grok = models_listed(
        &[
            ("grok-4.7", "grok-4.7"),
            ("grok-4.7-build-fast", "grok-4.7-build-fast"),
            ("grok-4.6", "grok-4.6"),
            ("grok-4.5", "grok-4.5"),
        ],
        "grok-4.7",
    );
    assert_eq!(
        up_front(&new_agent_settings(&grok, &NewAgentChoices::default())),
        ["grok-4.7", "grok-4.7-build-fast"]
    );

    // Antigravity's listing, its effort variants already one model each:
    // models of different names, and the orchestrators' bracketed names
    // are models, not versions, so nothing is older.
    let antigravity = models_listed(
        &[
            ("gemini-4-neon", "Gemini 4 Neon"),
            ("gemini-4-carbon", "Gemini 4 Carbon"),
            ("gemini-4-hydrogen", "Gemini 4 Hydrogen"),
            ("gemini-pro-orchestrator-neon", "Orchestrator (Neon)"),
            ("gemini-pro-orchestrator-argon", "Orchestrator (Argon)"),
            ("gemini-3.8-flash", "Gemini 3.8 Flash"),
            ("claude-opus-5-5", "Claude Opus 5.5"),
            ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
        ],
        "gemini-4-neon",
    );
    let view = new_agent_settings(&antigravity, &NewAgentChoices::default());
    assert!(view.models.iter().all(|model| !model.older));

    // OpenCode names nothing; its ids are read as names. A date stamp is
    // not a version part: Sonnet 4.5 of September is newer than Sonnet 4 of
    // May, though 20250514 is a bigger number than 5.
    let opencode = models_listed(
        &[
            ("opencode/big-pickle", ""),
            ("opencode/deepseek-v4.1-flash-free", ""),
            ("opencode/deepseek-v4-flash-free", ""),
            ("opencode/nemotron-3.5-lightning-free", ""),
            ("anthropic/claude-sonnet-4-20250514", ""),
            ("anthropic/claude-sonnet-4-5-20250929", ""),
        ],
        "",
    );
    assert_eq!(
        up_front(&new_agent_settings(&opencode, &NewAgentChoices::default())),
        [
            "opencode/big-pickle",
            "opencode/deepseek-v4.1-flash-free",
            "opencode/nemotron-3.5-lightning-free",
            "anthropic/claude-sonnet-4-5-20250929"
        ]
    );
}

/// The provider's default model is always offered up front, even when a
/// newer one of its line is listed: a person starting an agent without
/// choosing gets it, so it must not hide under "Older models".
#[test]
fn the_default_model_is_never_older() {
    let claude = models_listed(
        &[
            ("opus", "Opus 5.5"),
            ("claude-opus-4-8", "Opus 4.8"),
            ("claude-opus-4-7", "Opus 4.7"),
        ],
        "claude-opus-4-8",
    );
    assert_eq!(
        up_front(&new_agent_settings(&claude, &NewAgentChoices::default())),
        ["Opus 5.5", "Opus 4.8"]
    );
}

/// An older model in use is never tucked away: the current one is always
/// shown, and the newer one of its line stays offered beside it.
#[test]
fn the_current_model_is_never_older() {
    let claude = models_listed(
        &[
            ("opus", "Opus 5.5"),
            ("claude-opus-4-8", "Opus 4.8"),
            ("claude-opus-4-7", "Opus 4.7"),
        ],
        "opus",
    );
    let view = new_agent_settings(
        &claude,
        &NewAgentChoices {
            model: Some("claude-opus-4-8".into()),
            ..Default::default()
        },
    );
    let marks: Vec<(&str, bool, bool)> = view
        .models
        .iter()
        .map(|model| (model.value.as_str(), model.current, model.older))
        .collect();
    assert_eq!(
        marks,
        [
            ("opus", false, false),
            ("claude-opus-4-8", true, false),
            ("claude-opus-4-7", false, true),
        ]
    );
}

/// A row reads bright only while its agent rests with a turn the person has
/// not seen, and done only when nothing it left running will start it again.
#[test]
fn a_row_is_unseen_at_rest_and_done_with_nothing_left_running() {
    let mut fleet = FleetState::new();
    let finished = |id: &str, phase: Phase| {
        let mut agent = fleet_entry("a", id, phase, None, 100);
        agent.unseen_turn = 1;
        agent
    };
    let mut jobs = finished("jobs", Phase::Idle);
    jobs.status_mut().background_jobs = 1;
    let mut broke = finished("broke", Phase::Idle);
    broke.unseen_failed = true;
    let mut failed = finished("failed", Phase::Idle);
    failed.lifecycle = wire::Lifecycle::Exited as i32;
    failed.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::ProviderExited as i32,
        ..Default::default()
    });
    let mut settled = finished("settled", Phase::Idle);
    settled.lifecycle = wire::Lifecycle::Exited as i32;
    settled.filing = wire::Filing::Closed as i32;
    for msg in [
        listed(finished("done", Phase::Idle)),
        listed(jobs),
        listed(broke),
        listed(finished("lead", Phase::Idle)),
        fleet_row("a", "helper", Phase::Working, Some("lead"), 50),
        listed(finished("busy", Phase::Working)),
        listed(failed),
        listed(settled),
        fleet_row("a", "read", Phase::Idle, None, 100),
    ] {
        fleet.update(msg);
    }
    let reads = |id: &str| {
        let card = fleet_card(&fleet, b"a", id.as_bytes()).unwrap();
        (card.unseen, card.done)
    };
    assert_eq!(reads("done"), (true, true));
    assert_eq!(reads("jobs"), (true, false), "its job will start it again");
    assert_eq!(reads("lead"), (true, false), "its subagent will report");
    assert_eq!(reads("busy"), (false, false), "no news until it stops");
    assert_eq!(reads("broke"), (true, false), "its turn failed");
    assert_eq!(reads("failed"), (true, false), "a failure is not done");
    assert_eq!(reads("settled"), (false, false), "put away");
    assert_eq!(reads("read"), (false, false));
}
