//! View data goldens for every kind, derived from every interpreter
//! fixture: the interpreter's emission is committed the way the daemon
//! commits it (an order once per new key, a revision per record), reduced
//! into a session. Each provider subagent's part of a step is committed
//! under the subagent, into a session of its own, and the subagent gets a
//! fleet row under the agent from its start, its snapshots' phases and its
//! end, as the daemon makes it. Each frame records where the ask card and
//! the composer moved, in the agent's chat and in each subagent's, and how
//! the agents its rows open stand in the fleet; the rows, the overview,
//! the context and the settings are recorded once, as the fixture leaves
//! them, the agent's first and then each subagent's own chat. The rows'
//! streaming rules are held by the session spec and the views tests, not
//! frame by frame here.
//!
//! Beside each, `<fixture>.feed.golden` holds the fixture's feed as it
//! ends: folded, and with every finished turn opened, for the agent and
//! each subagent. Turn records are committed as the daemon commits them,
//! and a reader opening the chat from its outline is checked to draw the
//! same folded feed as the one that watched it happen.
//!
//! Goldens live in `tests/goldens/<kind>/<fixture>.golden` and are only
//! rewritten with `UI_VIEW_UPDATE_GOLDENS=1`; review the diff.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use interpret::acp::Acp;
use interpret::claude_pty::ClaudePty;
use interpret::claude_sdk::ClaudeSdk;
use interpret::codex::Codex;
use interpret::{Interpreter, Replayed, replay};
use ui_state::{FleetMsg, FleetState, InputOutcome, Msg, SessionState};
use ui_view::{
    FoldState, ToolRows, ask_card, chat_agents, composer, context, feed, overview,
    prompts_underway, queue_rows, refused_prompts, settings, sign_in,
};
use wire::{Kind, SessionEvent, session_event};

use crate::support::{self, TurnCommitter};

const UPDATE: &str = "UI_VIEW_UPDATE_GOLDENS";

fn fixtures(kind: &str) -> PathBuf {
    source_tree::crate_dir!()
        .join("../interpret/fixtures")
        .join(kind)
}

fn goldens(kind: &str) -> PathBuf {
    source_tree::crate_dir!().join("tests/goldens").join(kind)
}

fn clip(line: String) -> String {
    const MAX: usize = 400;
    if line.chars().count() <= MAX {
        return line;
    }
    let mut clipped: String = line.chars().take(MAX).collect();
    clipped.push('…');
    clipped
}

/// A question row's answers, ahead of the clipped row so they stay legible.
fn answered(kind: &ui_view::RowKind) -> String {
    let ui_view::RowKind::Ask(ui_view::AskRow::Questions {
        questions,
        answers,
        skipped,
        reply,
        resolution,
    }) = kind
    else {
        return String::new();
    };
    let answers: Vec<String> = questions
        .iter()
        .zip(answers)
        .map(|(question, answer)| {
            let mut said = answer.picked.join(", ");
            if let Some(other) = &answer.other {
                if !said.is_empty() {
                    said.push_str(", ");
                }
                let _ = write!(said, "{other:?}");
            }
            if answer.hidden {
                said.push_str("(hidden)");
            }
            if answer.skipped {
                said.push_str("(skipped)");
            }
            if let Some(note) = &answer.note {
                let _ = write!(said, " note={note:?}");
            }
            format!("{} = {said}", question.header)
        })
        .collect();
    let reply = reply
        .as_ref()
        .map(|reply| format!(" reply={reply:?}"))
        .unwrap_or_default();
    format!(
        "[{resolution:?}: {} skipped={skipped}{reply}] ",
        answers.join("; ")
    )
}

/// How a subagent is named here: `sub-` and its id's first eight hex
/// digits, as the daemon names it.
fn sub_name(agent_id: &[u8]) -> String {
    let hex = interpret::to_hex(agent_id);
    format!("sub-{}", &hex[..hex.len().min(8)])
}

/// What a row that opens an agent opens, and its group, ahead of the
/// clipped row so they stay legible.
fn opening(row: &ui_view::Row) -> String {
    let Some(agent) = &row.opens else {
        return String::new();
    };
    let mut said = format!("[opens={}", sub_name(agent));
    if let Some(group) = &row.group {
        let _ = write!(
            said,
            " group[{} x{}{}]",
            group.first,
            group.agents.len(),
            if group.open { " open" } else { "" }
        );
    }
    if row.collapsed {
        said.push_str(" collapsed");
    }
    said + "] "
}

fn describe_row(row: &ui_view::Row) -> String {
    let mut line = format!(
        "{:>4} {} {}{}{:?}",
        row.order,
        row.id,
        opening(row),
        answered(&row.kind),
        row.kind
    );
    if let Some(run) = &row.run {
        let _ = write!(
            line,
            " run[{}..{} x{}{}{}{}{}{}{}{}]",
            run.first,
            run.last,
            run.steps,
            run.recent
                .map(|after| format!(" recent={after}"))
                .unwrap_or_default(),
            if run.live { " live" } else { "" },
            if run.live_shown { " shown" } else { "" },
            run.hidden
                .as_ref()
                .map(|hidden| format!(" hidden={hidden:?}"))
                .unwrap_or_default(),
            if run.open_below { " open_below" } else { "" },
            if run.unresolved_failure {
                " unresolved"
            } else {
                ""
            },
            run.counts
                .as_ref()
                .map(|counts| format!(" {counts:?}"))
                .unwrap_or_default(),
        );
    }
    if let Some(decision) = &row.decision {
        let _ = write!(line, " decision={decision:?}");
    }
    if row.collapsed {
        line.push_str(" collapsed");
    }
    if row.attention {
        line.push_str(" attention");
    }
    if let Some(parent) = &row.parent {
        let _ = write!(line, " parent={parent}");
    }
    clip(line)
}

/// How the agents a chat's rows open stand in the fleet, and what each
/// group of them comes to.
fn describe_agents(agents: &ui_view::ChatAgents) -> String {
    let each: Vec<String> = agents
        .agents
        .iter()
        .map(|agent| {
            format!(
                "{} {:?} {:?}",
                sub_name(&agent.agent.agent),
                agent.name,
                agent.phase
            )
        })
        .collect();
    let groups: Vec<String> = agents
        .groups
        .iter()
        .map(|group| format!("{} {:?}", group.first, group.state))
        .collect();
    format!(
        "  agents [{}] groups [{}]",
        each.join(", "),
        groups.join(", ")
    )
}

/// A provider subagent as the harness holds it: its own session and
/// committer, its fleet row, and what its frames last recorded.
struct Sub {
    committer: TurnCommitter,
    state: SessionState,
    row: wire::Agent,
    /// The chat and call that started it.
    call: (Vec<u8>, String),
    last_card: Option<ui_view::AskCard>,
    last_composer: String,
}

fn listed(agent: &wire::Agent) -> FleetMsg {
    FleetMsg::Event(Box::new(wire::InventoryEvent {
        of: Some(wire::inventory_event::Of::Agent(agent.clone())),
    }))
}

/// Files one subagent's part of a step as the daemon does: its row first,
/// made at its start and set live again where it is continued, then its
/// items under it, then its end; its row's phase follows its snapshots.
/// Returns what its chat moved this frame.
fn commit_agent(
    kind: Kind,
    host: &wire::Agent,
    subs: &mut BTreeMap<Vec<u8>, Sub>,
    order: &mut Vec<Vec<u8>>,
    fleet: &mut FleetState,
    part: &wire::AgentStep,
    at: i64,
) -> Vec<String> {
    let name = sub_name(&part.agent_id);
    if let Some(start) = &part.start
        && !subs.contains_key(&part.agent_id)
    {
        let row = wire::Agent {
            agent_id: part.agent_id.clone(),
            host_id: host.host_id.clone(),
            kind: kind as i32,
            // Run by its parent's provider process, as the daemon names it.
            provider: host.provider.clone(),
            name: name.clone(),
            lifecycle: wire::Lifecycle::Live as i32,
            status: Some(Box::new(wire::AgentStatus {
                phase: wire::Phase::Working as i32,
                title: Some(start.title.clone()).filter(|title| !title.is_empty()),
                ..wire::AgentStatus::default()
            })),
            incarnation: 1,
            parent: Some(wire::AgentRef {
                host_id: host.host_id.clone(),
                agent_id: host.agent_id.clone(),
            }),
            native: Some(wire::NativeChild {
                provider_child_id: start.provider_child_id.clone(),
            }),
            ..wire::Agent::default()
        };
        let mut state = SessionState::new(row.clone(), support::CAP);
        state.update(Msg::Event(SessionEvent {
            of: Some(session_event::Of::CaughtUp(wire::CaughtUp { revision: 0 })),
        }));
        order.push(part.agent_id.clone());
        subs.insert(
            part.agent_id.clone(),
            Sub {
                committer: TurnCommitter::default(),
                state,
                row,
                call: (start.call_agent_id.clone(), start.call_key.clone()),
                last_card: None,
                last_composer: String::new(),
            },
        );
    }
    // A part for a subagent whose start the daemon never saw is skipped.
    let Some(sub) = subs.get_mut(&part.agent_id) else {
        return vec![format!("  [{name}] skipped: no start")];
    };
    if part.start.is_some() && sub.row.lifecycle == wire::Lifecycle::Exited as i32 {
        sub.row.lifecycle = wire::Lifecycle::Live as i32;
        sub.row.status_mut().phase = wire::Phase::Working as i32;
        sub.row.exit = None;
    }
    for event in sub.committer.commit_agent(part) {
        let outcome = sub.state.update(Msg::Event(event));
        assert!(
            outcome.need_get.is_none(),
            "a committed append always has its base"
        );
    }
    if let Some(snapshot) = &part.snapshot {
        sub.row.status_mut().phase = snapshot.phase() as i32;
    }
    if let Some(end) = &part.end {
        sub.row.lifecycle = wire::Lifecycle::Exited as i32;
        sub.row.exit = Some(wire::IncarnationEnd {
            cause: end.cause,
            detail: end.detail.clone(),
        });
    }
    sub.state.update(Msg::Entry(sub.row.clone()));
    fleet.update(listed(&sub.row));
    let mut lines = Vec::new();
    let card = ask_card(&sub.state);
    if card != sub.last_card {
        lines.push(format!("  [{name}]{}", describe_card(card.as_ref())));
        sub.last_card = card;
    }
    let composing = format!(
        "  [{name}] composer {:?} activity={:?} phase={:?}",
        composer(&sub.state, at).mode,
        sub.state.activity(at).map(|activity| activity.kind),
        sub.state.phase(),
    );
    if composing != sub.last_composer {
        lines.push(clip(composing.clone()));
        sub.last_composer = composing;
    }
    lines
}

fn describe_card(card: Option<&ui_view::AskCard>) -> String {
    let Some(card) = card else {
        return "  ask none".into();
    };
    let choices: Vec<String> = card
        .choices
        .iter()
        .map(|choice| {
            format!(
                "{:?}{}{}",
                choice.outcome,
                if choice.primary { "*" } else { "" },
                if choice.takes_note { "+note" } else { "" }
            )
        })
        .collect();
    format!(
        "  ask {} -> {:?} {}/{} {:?}\n    choices {}\n    body {}",
        card.key,
        card.item_key,
        card.position,
        card.count,
        card.state,
        choices.join(", "),
        clip(format!("{:?}", card.body))
    )
}

/// Replays a fixture's emission through the session and renders the views,
/// then the feeds.
fn render(kind: Kind, provider: &str, frames: &[Replayed]) -> (String, String) {
    let host = wire::Agent {
        provider: provider.to_owned(),
        ..support::agent(kind, wire::Phase::NeedsYou)
    };
    let mut state = SessionState::new(host.clone(), support::CAP);
    let mut committer = TurnCommitter::default();
    let mut fleet = FleetState::new();
    fleet.update(listed(&host));
    let mut subs = BTreeMap::new();
    let mut started = Vec::new();
    let mut out = String::new();
    let open = HashSet::new();
    let tools = ToolRows::Collapse { open: &open };
    let mut last_card = None;
    let mut last_composer = String::new();
    let mut last_agents = ui_view::ChatAgents::default();
    let mut fetched = None;
    for (index, frame) in frames.iter().enumerate() {
        let mut lines = Vec::new();
        if let Some(input) = &frame.input {
            state.update(Msg::Send(input.clone()));
        }
        for (id, verdict) in &frame.replies {
            state.update(Msg::Sent(id.clone(), InputOutcome::Reply(verdict.clone())));
        }
        for event in committer.commit(&frame.step) {
            let outcome = state.update(Msg::Event(event));
            assert!(
                outcome.need_get.is_none(),
                "a committed append always has its base"
            );
        }
        if index == 0 {
            state.update(Msg::Event(SessionEvent {
                of: Some(session_event::Of::CaughtUp(wire::CaughtUp {
                    revision: committer.committer.revision,
                })),
            }));
        }
        // The catalogue as a client fetches it once the snapshot names it.
        if let Some((hash, catalogue)) = &frame.catalogue {
            state.update(Msg::Catalogue {
                hash: hash.clone(),
                catalogue: catalogue.clone(),
            });
            fetched = Some((hash.clone(), catalogue.clone()));
        }
        let card = ask_card(&state);
        if card != last_card {
            lines.push(describe_card(card.as_ref()));
            last_card = card;
        }
        let at = frame
            .step
            .items
            .iter()
            .chain(frame.step.agents.iter().flat_map(|part| &part.items))
            .map(|item| item.at_ms)
            .max()
            .unwrap_or(0);
        let mut agent_lines = Vec::new();
        for part in &frame.step.agents {
            agent_lines.extend(commit_agent(
                kind,
                &host,
                &mut subs,
                &mut started,
                &mut fleet,
                part,
                at,
            ));
        }
        // Placed as if each prompt was first drawn in the queue: where a
        // prompt is drawn is the client's memory, not the session's.
        let composing = format!(
            "  composer {:?} activity={:?} queue={:?} underway={:?} refused={:?}",
            composer(&state, at).mode,
            state.activity(at).map(|activity| activity.kind),
            queue_rows(&state),
            prompts_underway(&state),
            refused_prompts(&state)
        );
        if composing != last_composer {
            lines.push(clip(composing.clone()));
            last_composer = composing;
        }
        let agents = chat_agents(&state, &fleet);
        if agents != last_agents {
            lines.push(clip(describe_agents(&agents)));
            last_agents = agents;
        }
        lines.extend(agent_lines);
        if !lines.is_empty() {
            let _ = writeln!(out, "## {index} {}", clip(frame.label.clone()));
            for line in lines {
                let _ = writeln!(out, "{line}");
            }
        }
    }
    let _ = writeln!(out, "== chat");
    for row in crate::support::all_rows(&state, tools) {
        let _ = writeln!(out, "  {}", describe_row(&row));
    }
    let _ = writeln!(out, "== overview {:?}", overview(&state, None));
    let _ = writeln!(
        out,
        "== context {:?} sign-in {:?}",
        context(&state),
        sign_in(&state)
    );
    describe_settings(&mut out, &state);
    for agent in &started {
        let sub = &subs[agent];
        let (call_agent, call_key) = &sub.call;
        let _ = writeln!(
            out,
            "== agent {} {:?} started by {}/{call_key}",
            sub.row.name,
            sub.row.title().unwrap_or_default(),
            if *call_agent == host.agent_id || !subs.contains_key(call_agent) {
                "host".to_owned()
            } else {
                sub_name(call_agent)
            },
        );
        let _ = writeln!(
            out,
            "  composer {:?} phase={:?}",
            composer(&sub.state, 0).mode,
            sub.state.phase()
        );
        let _ = writeln!(out, "== chat");
        for row in crate::support::all_rows(&sub.state, tools) {
            let _ = writeln!(out, "  {}", describe_row(&row));
        }
        let _ = writeln!(out, "== overview {:?}", overview(&sub.state, None));
        let _ = writeln!(
            out,
            "  changes: {:?} commands={}",
            settings(&sub.state).changeable,
            settings(&sub.state).commands.len()
        );
    }
    let mut feeds = String::new();
    describe_feeds(&mut feeds, "", &state);
    check_opening(&host, &state, &committer, fetched, "the agent");
    for agent in &started {
        let sub = &subs[agent];
        describe_feeds(&mut feeds, &format!(" of {}", sub.row.name), &sub.state);
        check_opening(&sub.row, &sub.state, &sub.committer, None, &sub.row.name);
    }
    (out, feeds)
}

/// The feed folded, then with every finished turn opened.
fn describe_feeds(out: &mut String, whose: &str, state: &SessionState) {
    let folded = FoldState::default();
    let _ = writeln!(out, "== feed{whose}, folded");
    for row in feed(state, &folded).rows {
        let _ = writeln!(out, "  {}", describe_feed_row(&row));
    }
    let open = FoldState {
        turns: state
            .transcript()
            .turns()
            .filter(|turn| turn.finished())
            .map(|turn| turn.id())
            .collect(),
        ..FoldState::default()
    };
    let _ = writeln!(out, "== feed{whose}, every turn open");
    for row in feed(state, &open).rows {
        let _ = writeln!(out, "  {}", describe_feed_row(&row));
    }
}

/// A reader opening the chat now, from its outline, sees the folded feed
/// the reader who watched it happen sees.
fn check_opening(
    agent: &wire::Agent,
    live: &SessionState,
    committer: &TurnCommitter,
    fetched: Option<(Vec<u8>, wire::Catalogue)>,
    whose: &str,
) {
    let mut opened = SessionState::new(agent.clone(), support::CAP);
    opened.update(Msg::Entry(live.agent().clone()));
    for event in committer.opening() {
        opened.update(Msg::Event(event));
    }
    if let Some((hash, catalogue)) = fetched {
        opened.update(Msg::Catalogue { hash, catalogue });
    }
    if let Err(broken) = opened.transcript().check() {
        panic!("{whose}'s outline opening is broken: {broken}");
    }
    let folded = FoldState::default();
    let (watched, read) = (feed(live, &folded).rows, feed(&opened, &folded).rows);
    let line = |rows: &[ui_view::Row]| {
        rows.iter()
            .map(describe_feed_row)
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(
        line(&read),
        line(&watched),
        "{whose}'s chat opened from its outline draws otherwise than it did live"
    );
}

/// A feed row: a turn's line in the words a client says it with, any
/// other row as the chat's rows are described, with where it stands in its
/// run.
fn describe_feed_row(row: &ui_view::Row) -> String {
    use ui_view::{Placement, RowKind, TurnEnding};
    if let RowKind::TurnLine(line) = &row.kind {
        let took = line.duration_ms.map(duration).unwrap_or_default();
        let mut said = match line.outcome {
            TurnEnding::Completed => format!("Worked for {took}"),
            TurnEnding::Stopped => format!("Stopped after {took}"),
            TurnEnding::Failed => format!("Failed after {took}"),
            TurnEnding::Exited | TurnEnding::Ended => format!("Ended after {took}"),
        };
        said.push_str(if line.open { " ⌄" } else { " ›" });
        if !line.detail.is_empty() {
            let _ = write!(said, " [{}]", line.detail);
        }
        for (flag, word) in [
            (line.loading, "loading"),
            (line.unreachable, "unreachable"),
            (line.failed, "failed"),
        ] {
            if flag {
                let _ = write!(said, " {word}");
            }
        }
        return clip(format!("{:>4} {} ── {said}", row.order, row.id));
    }
    let placed = match &row.placement {
        Placement::Own => String::new(),
        Placement::Under { counts, open } => {
            format!(
                " under[{}{}]",
                counted(counts),
                if *open { " open" } else { "" }
            )
        }
        Placement::Folded { counts } => format!(" folded[{}]", counted(counts)),
        Placement::Kept => " kept".into(),
    };
    clip(format!("{}{placed}", describe_row(row)))
}

/// A run's counts, what is not zero.
fn counted(counts: &ui_view::RunCounts) -> String {
    let all = [
        (counts.commands, "commands"),
        (counts.edits, "edits"),
        (counts.reads, "reads"),
        (counts.searches, "searches"),
        (counts.lists, "lists"),
        (counts.fetches, "fetches"),
        (counts.subagents, "subagents"),
        (counts.other, "other"),
        (counts.denied, "denied"),
    ];
    all.iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, what)| format!("{count} {what}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// "1m 31s", "14s", "340ms".
fn duration(ms: i64) -> String {
    let ms = ms.max(0);
    if ms < 1_000 {
        return format!("{ms}ms");
    }
    let secs = ms / 1_000;
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {}s", secs / 60, secs % 60)
    }
}

/// The settings view, one choice per line: the current one starred, one
/// the catalogue does not list marked unlisted; how each setting changes;
/// and what the composer says of them.
fn describe_settings(out: &mut String, state: &SessionState) {
    let view = settings(state);
    let marks = |current: bool, unlisted: bool| {
        format!(
            "{}{}",
            if current { "*" } else { " " },
            if unlisted { " unlisted" } else { "" }
        )
    };
    let _ = writeln!(out, "== settings");
    for model in &view.models {
        let _ = writeln!(
            out,
            "  model{} {} {:?} efforts=[{}]{}",
            marks(model.current, model.unlisted),
            model.value,
            model.display_name,
            model.efforts.join(","),
            model
                .default_effort
                .as_ref()
                .map(|effort| format!(" default={effort}"))
                .unwrap_or_default()
        );
    }
    for effort in &view.efforts {
        let _ = writeln!(
            out,
            "  effort{} {}{}",
            marks(effort.current, effort.unlisted),
            effort.value,
            if effort.default { " (default)" } else { "" }
        );
    }
    for permission in &view.permissions {
        let _ = writeln!(
            out,
            "  permission{}{} {:?} {:?}{}{}{}",
            marks(permission.current, permission.unlisted),
            if permission.custom { " custom" } else { "" },
            permission.value,
            permission.display_name,
            if permission.normal { " normal" } else { "" },
            if permission.never_asks {
                " never_asks"
            } else {
                ""
            },
            if permission.settable {
                ""
            } else {
                " unsettable"
            }
        );
    }
    for mode in &view.modes {
        let _ = writeln!(
            out,
            "  mode{} {:?} {:?}{}{}",
            marks(mode.current, mode.unlisted),
            mode.value,
            mode.display_name,
            if mode.normal { " normal" } else { "" },
            if mode.settable { "" } else { " unsettable" }
        );
    }
    let _ = writeln!(
        out,
        "  changes: model {:?} · effort {:?} · permission {:?} · mode {:?}",
        view.changeable.model,
        view.changeable.effort,
        view.changeable.permission,
        view.changeable.mode
    );
    for command in &view.commands {
        let _ = writeln!(
            out,
            "  command /{} source={:?} hint={:?} {}",
            command.name,
            command.source,
            command.argument_hint,
            clip(format!("{:?}", command.description))
        );
    }
    let controls = ui_view::controls(state);
    let _ = writeln!(
        out,
        "  controls: model={:?} effort={:?} permission={:?} mode={:?}",
        controls.model,
        controls.effort,
        controls.permission.map(|permission| if permission.custom {
            "custom".to_owned()
        } else {
            permission.value
        }),
        controls.mode.map(|mode| mode.value)
    );
}

fn check(
    kind: Kind,
    dir: &str,
    name: &str,
    frames: Result<Vec<Replayed>, String>,
) -> Option<String> {
    let frames = match frames {
        Ok(frames) => frames,
        Err(error) => return Some(format!("{dir}/{name}: {error}")),
    };
    // The agent's provider, as the fixture's spec names it, else the one
    // whose fixtures these are: an ACP fixture always names its agent.
    let fixture: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(fixtures(dir).join(format!("{name}.json"))).unwrap(),
    )
    .unwrap();
    let own = match kind {
        Kind::Codex => wire::agents::CODEX,
        _ => wire::agents::CLAUDE,
    };
    let provider = fixture["spec"]["provider"]
        .as_str()
        .filter(|provider| !provider.is_empty())
        .unwrap_or(own);
    let (rendered, feeds) = render(kind, provider, &frames);
    let failures: Vec<String> = [("golden", rendered), ("feed.golden", feeds)]
        .into_iter()
        .filter_map(|(suffix, rendered)| compare(dir, name, suffix, &rendered))
        .collect();
    (!failures.is_empty()).then(|| failures.join("\n"))
}

fn compare(dir: &str, name: &str, suffix: &str, rendered: &str) -> Option<String> {
    let path = goldens(dir).join(format!("{name}.{suffix}"));
    if std::env::var(UPDATE).as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, rendered).unwrap();
        return None;
    }
    match std::fs::read_to_string(&path) {
        Ok(golden) if golden == rendered => None,
        Ok(golden) => {
            let name = format!("{name}.{suffix}");
            let at = golden
                .lines()
                .zip(rendered.lines())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| golden.lines().count().min(rendered.lines().count()));
            Some(format!(
                "{dir}/{name}: golden differs at line {}\n  golden:   {}\n  rendered: {}",
                at + 1,
                golden.lines().nth(at).unwrap_or("<end>"),
                rendered.lines().nth(at).unwrap_or("<end>")
            ))
        }
        Err(_) => Some(format!(
            "{dir}/{name}.{suffix}: no golden; run with {UPDATE}=1 and review"
        )),
    }
}

fn run_all<I: Interpreter>(kind: Kind, dir: &str) {
    let mut failures = Vec::new();
    let mut names: Vec<String> = std::fs::read_dir(fixtures(dir))
        .unwrap()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()? == "json")
                .then(|| path.file_stem().unwrap().to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    assert!(!names.is_empty());
    let mut expected = HashSet::new();
    for name in &names {
        let path = fixtures(dir).join(format!("{name}.json"));
        let frames = replay::<I>(&path);
        expected.insert(format!("{name}.golden"));
        expected.insert(format!("{name}.feed.golden"));
        failures.extend(check(kind, dir, name, frames));
    }
    // A golden whose fixture is gone is stale.
    if let Ok(entries) = std::fs::read_dir(goldens(dir)) {
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            if !expected.contains(&file) {
                failures.push(format!("{dir}/{file}: golden has no fixture"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn claude_pty_view_goldens() {
    run_all::<ClaudePty>(Kind::ClaudePty, "claude_pty");
}

#[test]
fn claude_sdk_view_goldens() {
    run_all::<ClaudeSdk>(Kind::ClaudeSdk, "claude_sdk");
}

#[test]
fn codex_view_goldens() {
    run_all::<Codex>(Kind::Codex, "codex");
}

#[test]
fn acp_view_goldens() {
    run_all::<Acp>(Kind::Acp, "acp");
}
