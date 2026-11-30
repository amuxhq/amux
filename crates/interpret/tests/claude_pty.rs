//! The Claude PTY interpreter against the terminal sessions amux recorded
//! live, two transcript captures and authored facts for what no recording
//! shows.

use std::path::{Path, PathBuf};

use interpret::claude_pty::ClaudePty;
use interpret::{Effect, Event, Interpreter, claude_pty_input, run_golden};

fn fixtures() -> PathBuf {
    source_tree::crate_dir!().join("fixtures/claude_pty")
}

fn golden(name: &str) {
    run_golden::<ClaudePty>(&fixtures().join(format!("{name}.json"))).assert_ok();
}

macro_rules! goldens {
    ($($test:ident => $fixture:literal,)*) => {
        $(
            #[test]
            fn $test() {
                golden($fixture);
            }
        )*

        const FIXTURES: &[&str] = &[$($fixture),*];
    };
}

goldens! {
    amuxs_own_tools_draw_a_message_or_nothing => "amux_tools",
    claudes_own_title_shows_until_a_person_names_it => "session_title",
    lifecycle_events_write_boundaries_and_interrupt => "lifecycle",
    plans_are_items_with_their_verdict => "plans",
    a_question_takes_a_reply_instead => "question_reply",
    a_question_of_several_can_be_skipped => "question_skip",
    recorded_task_tools => "recorded_task_tools",
    recorded_text_turn => "recorded_text_turn",
    recorded_permission_callback => "recorded_permission_callback",
    recorded_interrupted => "recorded_interrupted",
    recorded_resumed => "recorded_resumed",
    recorded_live_plan => "recorded_live_plan",
    recorded_live_questions => "recorded_live_questions",
    recorded_multi_turn => "recorded_multi_turn",
    recorded_compacted => "recorded_compacted",
    recorded_cleared => "recorded_cleared",
    recorded_configured_turn => "recorded_configured_turn",
    recorded_question_asked => "recorded_question_asked",
    recorded_question_every_shape => "recorded_question_every_shape",
    recorded_question_dismissed => "recorded_question_dismissed",
    recorded_plan_reviewed => "recorded_plan_reviewed",
    recorded_failing_command => "recorded_failing_command",
    recorded_task_list => "recorded_task_list",
    recorded_background_shell => "recorded_background_shell",
    recorded_subagent_task => "recorded_subagent_task",
    recorded_subagents_parallel => "recorded_subagents_parallel",
    recorded_subagent_nested => "recorded_subagent_nested",
    recorded_subagent_ask => "recorded_subagent_ask",
    recorded_subagent_stopped => "recorded_subagent_stopped",
    recorded_subagent_stopped_foreground => "recorded_subagent_stopped_foreground",
    recorded_subagent_continued => "recorded_subagent_continued",
    recorded_subagent_resumed => "recorded_subagent_resumed",
    recorded_subagent_amux_tools => "recorded_subagent_amux_tools",
    recorded_subagent_elicitation => "recorded_subagent_elicitation",
    recorded_image => "recorded_image",
    recorded_sign_in_problem => "recorded_sign_in_problem",
    recorded_steer_folded => "recorded_steer_folded",
    recorded_mode_cycle => "recorded_mode_cycle",
    recorded_long_prompt => "recorded_long_prompt",
    recorded_api_error => "recorded_api_error",
    recorded_permission_scoped => "recorded_permission_scoped",
    recorded_permission_denied => "recorded_permission_denied",
    recorded_terminal_allow => "recorded_terminal_allow",
    recorded_terminal_escape => "recorded_terminal_escape",
    recorded_terminal_question => "recorded_terminal_question",
    recorded_socket_delivery => "recorded_socket_delivery",
    calls_open_on_their_rows_and_hooks_make_none => "calls_open_on_their_rows",
    asks_open_on_the_hook_and_close_only_on_facts => "ask_rules",
    a_spent_limit_blocks_the_agent_until_the_next_turn => "usage_limit",
    a_late_row_for_amuxs_own_prompt_leaves_the_ask_open => "late_prompt_row",
    a_prompt_row_behind_its_hooks_still_comes_first => "prompt_row_precedes_its_calls",
    the_trust_dialog_is_a_question_a_prompt_waits_behind => "trust_dialog",
    the_trust_question_exits_or_closes_when_trusted_elsewhere => "trust_dialog_exit_and_elsewhere",
    answers_through_amux_become_hook_decisions => "answers",
    semantic_inputs_become_effects => "inputs",
    send_now_steers_a_queued_prompt_into_the_running_turn => "steering",
    a_background_subagent_completes_with_its_notification => "subagent_notification",
    boundaries_carry_the_provider_session_and_version => "boundaries",
    rows_no_recording_shows => "rows",
    a_tool_servers_form_or_link_is_answered_through_its_hook => "elicitation",
    replies_stream_as_claude_draws_them => "streaming",
    another_conversations_hooks_are_let_go => "switched_away_hooks",
    hooks_naming_another_session_are_let_go => "foreign_session_hooks",
    a_form_answered_before_its_calls_row_lands_on_its_own_key => "form_answered_before_its_row",
    a_form_is_left_to_claudes_dialog_while_someone_watches_its_terminal => "form_left_to_terminal",
    a_refusal_claude_made_on_its_own_lands_on_the_call => "permission_denied",
    a_pasted_prompt_reads_as_what_was_sent => "pasted_prompt",
}

#[test]
fn every_fixture_has_a_test() {
    let mut on_disk = std::fs::read_dir(fixtures())
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            (path.extension()? == "json").then(|| path.file_stem()?.to_str().map(str::to_owned))?
        })
        .collect::<Vec<_>>();
    on_disk.sort();
    let mut named = FIXTURES
        .iter()
        .map(|name| (*name).to_owned())
        .collect::<Vec<_>>();
    named.sort();
    assert_eq!(on_disk, named);
}

/// The consumption point for agent messages on a terminal Claude: an
/// accepted message stays pending, gating a one-shot exit, until Claude
/// shows it to the model; then the pending set is empty.
#[test]
fn agent_messages_leave_the_pending_set_when_claude_shows_them_to_the_model() {
    let spec = wire::AgentSpec {
        agent_id: b"recipient".to_vec(),
        ..Default::default()
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    for (id, text) in [
        ("env-idle", "A2A_SOCKET_IDLE_21240"),
        ("env-busy", "A2A_SOCKET_BUSY_21240"),
    ] {
        let envelope = wire::Envelope {
            id: id.as_bytes().to_vec(),
            body: Some(wire::envelope::Body::Message(wire::MessageBody {
                text: text.to_owned(),
                ..Default::default()
            })),
            ..Default::default()
        };
        ClaudePty::step(&mut state, Event::AgentMessage(envelope));
    }
    assert_eq!(state.shared().pending_messages().len(), 2);
    assert!(!state.shared().quiescent());
    let recording = std::fs::read(
        source_tree::crate_dir!()
            .join("fixtures/claude_pty/transcripts/socket_delivery.rows.jsonl"),
    )
    .unwrap();
    let mut consumed_after = Vec::new();
    for (index, event) in ClaudePty::recording("transcript_rows", &recording)
        .unwrap()
        .into_iter()
        .enumerate()
    {
        let before = state.shared().pending_messages().len();
        ClaudePty::step(&mut state, event);
        if state.shared().pending_messages().len() < before {
            consumed_after.push(index);
        }
    }
    assert_eq!(consumed_after.len(), 2, "each message consumed once");
    // The recording ends as Claude starts answering the second message, so
    // the agent is busy, but nothing it accepted is still waiting.
    assert!(state.shared().pending_messages().is_empty());
}

/// Every fixture input the shared vocabulary names has a terminal arm.
#[test]
fn the_fixture_vocabulary_maps_to_terminal_inputs() {
    let cycle = interpret::FixtureInput::CyclePermissionMode {};
    assert!(claude_pty_input(b"k".to_vec(), &cycle).is_some());
}

/// The attach tool's element in a reply's transcript row becomes an
/// attachment at its place; a malformed element stays text.
#[test]
fn an_attachment_element_in_a_reply_becomes_an_item_attachment() {
    let attachment = wire::Attachment {
        of: Some(wire::attachment::Of::Image(wire::BlobRef {
            hash: vec![0xab; 32],
            name: "chart.png".into(),
            mime: "image/png".into(),
            size: 42,
        })),
        ..Default::default()
    };
    let path = Path::new("/home/me/agents/a/blobs").join("ab".repeat(32));
    let element = attachments::element(&attachment, Some(&path));
    let row = serde_json::json!({
        "type": "assistant",
        "uuid": "u1",
        "timestamp": "2026-09-28T10:00:00Z",
        "message": {"role": "assistant", "content": [{
            "type": "text",
            "text": format!("Here is the chart: {element} and a broken <amux-attachment kind=\"image\"/>."),
        }]},
    });
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        ..Default::default()
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    let mut item = None;
    for event in ClaudePty::recording("transcript_rows", format!("{row}\n").as_bytes()).unwrap() {
        let step = ClaudePty::step(&mut state, event).step;
        item = step
            .items
            .into_iter()
            .find(|item| item.key == "u1")
            .or(item);
    }
    let item = item.expect("the reply's item");
    assert_eq!(
        item.text,
        "Here is the chart: \u{FFFC} and a broken <amux-attachment kind=\"image\"/>."
    );
    assert_eq!(item.attachments, vec![attachment]);
}

/// A prompt queued with a pasted image is written as content blocks, text
/// then image. Steered into the running turn, its queued-command row is
/// still the steer: the steered entry leaves the queue as a steer item.
#[test]
fn a_queued_prompt_with_an_image_is_still_the_steer() {
    use interpret::{Channel, Fact, FixtureInput};
    use prost::Message as _;
    use serde_json::{Value, json};

    let fixture: Value = serde_json::from_slice(
        &std::fs::read(fixtures().join("steering.json")).expect("steering fixture"),
    )
    .unwrap();
    let events = fixture["events"].as_array().unwrap();
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        ..Default::default()
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    // Up to Claude taking the steered prompt from its queue.
    let mut queued_row = None;
    for event in events {
        if let Some(input) = event.get("input") {
            let mut input = input.as_object().unwrap().clone();
            let id = input.remove("id").unwrap();
            let fixture_input: FixtureInput = serde_json::from_value(Value::Object(input)).unwrap();
            let input =
                ClaudePty::fixture_input(id.as_str().unwrap().as_bytes().to_vec(), &fixture_input)
                    .expect("a terminal input");
            ClaudePty::step(&mut state, Event::Input(input));
            continue;
        }
        let fact = &event["fact"];
        if fact["json"]["attachment"]["type"] == "queued_command" {
            queued_row = Some(fact["json"].clone());
            break;
        }
        let channel = match fact["channel"].as_str().unwrap() {
            "hook" => Channel::Hook,
            "transcript" => Channel::Transcript,
            other => panic!("channel {other}"),
        };
        ClaudePty::step(
            &mut state,
            Event::Fact(Fact {
                channel,
                payload: fact["json"].to_string().into_bytes(),
            }),
        );
    }
    let steered = |state: &interpret::claude_pty::State| {
        state
            .shared()
            .queue()
            .entries()
            .iter()
            .any(|entry| entry.input_id == b"p1" && entry.steer)
    };
    assert!(steered(&state), "p1 is steered before its row");

    let mut row = queued_row.expect("the queued-command row");
    row["attachment"]["prompt"] = json!([
        {"type": "text", "text": "[Image #1]\n\nUse the staging config."},
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="}},
    ]);
    row["attachment"]["imagePasteIds"] = json!([1]);
    let stepped = ClaudePty::step(
        &mut state,
        Event::Fact(Fact {
            channel: Channel::Transcript,
            payload: row.to_string().into_bytes(),
        }),
    );
    let [item] = &stepped.step.items[..] else {
        panic!("one item: {:?}", stepped.step.items);
    };
    assert_eq!(item.input_id, b"p1");
    assert_eq!(item.text, "[Image #1]\n\nUse the staging config.");
    let body = wire::ClaudeItem::decode(item.body.as_slice()).unwrap();
    assert!(
        matches!(body.kind, Some(wire::claude_item::Kind::Steer(_))),
        "{body:?}"
    );
    assert!(!steered(&state), "p1 left the queue");
    assert!(state.shared().queue().is_empty());
}

/// A job terminal Claude listed at a turn end and then it exits: the list empties on the exit, and
/// a new incarnation from a checkpoint that still listed it starts empty.
#[test]
fn the_job_list_empties_when_terminal_claude_exits() {
    let jobs = |step: &wire::Step| {
        step.snapshot.as_ref().map(|snapshot| {
            let background = snapshot.jobs.clone().unwrap_or_default();
            (background.known, background.jobs.len())
        })
    };
    let (mut state, spec) =
        interpret::run_until::<ClaudePty>(&fixtures().join("rows.json"), |step| {
            jobs(step).is_some_and(|(_, running)| running > 0)
        })
        .unwrap()
        .expect("the fixture lists a job");
    let checkpoint = interpret::encode_checkpoint(&state);

    let exited = ClaudePty::step(&mut state, Event::ProviderExit { code: Some(0) });
    let listed: <ClaudePty as Interpreter>::State =
        interpret::decode_checkpoint(&checkpoint).unwrap();
    let next = wire::AgentSpec {
        incarnation: spec.incarnation + 1,
        ..spec
    };
    let (_, step) = ClaudePty::reincarnate(listed, &next);
    assert_eq!(
        (jobs(&exited.step), jobs(&step)),
        (Some((true, 0)), Some((true, 0))),
        "emptied on exit, and empty in a new incarnation"
    );
}

/// A client that showed Claude's terminal when its process ended never
/// says it left, and the next process counts its own clients: a form that
/// reaches the new incarnation is held for amux's clients, not left to a
/// terminal nobody may be looking at.
#[test]
fn a_new_incarnation_holds_forms_whoever_watched_the_last() {
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        ..Default::default()
    };
    let fact = |channel, json: serde_json::Value| {
        Event::Fact(interpret::Fact {
            channel,
            payload: json.to_string().into_bytes(),
        })
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    ClaudePty::step(
        &mut state,
        fact(
            interpret::Channel::Agent,
            serde_json::json!({"type": "watched", "watched": true}),
        ),
    );
    ClaudePty::step(&mut state, Event::ProviderExit { code: Some(0) });
    let next = wire::AgentSpec {
        incarnation: spec.incarnation + 1,
        ..spec
    };
    let (mut state, _) = ClaudePty::reincarnate(state, &next);
    let mut effects = Vec::new();
    for event in [
        fact(
            interpret::Channel::Hook,
            serde_json::json!({
                "hook_event_name": "SessionStart", "source": "resume", "session_id": "s1",
                "transcript_path": "/t/s1.jsonl", "model": "claude-opus-5-5",
            }),
        ),
        fact(
            interpret::Channel::Hook,
            serde_json::json!({
                "amux_reply": 7, "hook_event_name": "Elicitation", "session_id": "s1",
                "transcript_path": "/t/s1.jsonl", "mcp_server_name": "github",
                "message": "github needs your input", "mode": "form",
                "requested_schema": {"type": "object", "properties": {}},
            }),
        ),
    ] {
        effects.extend(ClaudePty::step(&mut state, event).effects);
    }
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::HookAnswer { id: 7, .. })),
        "the form's hook was let go in a new incarnation nobody watches: {effects:?}"
    );
}

/// A child's failed report as its daemon hands it over: no text, the cause
/// as data.
fn failed_report(id: &[u8]) -> Event {
    Event::AgentMessage(wire::Envelope {
        id: id.to_vec(),
        from: Some(wire::Sender {
            value: Some(wire::sender::Value::Agent(wire::AgentSender {
                name: "child".into(),
                ..Default::default()
            })),
        }),
        body: Some(wire::envelope::Body::Report(wire::ChildReport {
            end: Some(wire::child_report::End::Exited(wire::Exited {
                ended: Some(wire::IncarnationEnd {
                    cause: wire::ExitCause::ProviderExited as i32,
                    detail: Some("exit code 1".into()),
                }),
            })),
            ..Default::default()
        })),
        ..Default::default()
    })
}

/// A failed report carries its cause as data; the interpreter words it, and
/// Claude is told in those words under its sender's label, while the
/// transcript shows the words alone.
#[test]
fn a_failed_report_is_worded_for_the_parents_provider() {
    // Idle, so Claude takes it at once and its row is drawn with it.
    let (mut state, _) = started_claude();
    let stepped = ClaudePty::step(&mut state, failed_report(b"env-failed"));
    let injected = stepped.effects.iter().find_map(|effect| match effect {
        Effect::Inject { text, .. } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(
        injected.as_deref(),
        Some("[agent child stopped: the provider exited: exit code 1]")
    );
    assert_eq!(
        stepped.step.items[0].text,
        "the provider exited: exit code 1"
    );
}

/// An agent message Claude cannot take as it arrives (still starting, or
/// busy) is handed to its socket at once, but its row waits until Claude
/// shows it to the model: drawn then, it is the first item and the named
/// opener of the turn Claude runs for it, not a loose row above that turn.
#[test]
fn an_agent_message_claude_takes_later_opens_the_turn_it_is_shown_in() {
    let (mut state, _) = ClaudePty::initial(&wire::AgentSpec::default());
    let envelope = wire::Envelope {
        id: b"env-1".to_vec(),
        body: Some(wire::envelope::Body::Message(wire::MessageBody {
            text: "look at the diff".to_owned(),
            ..Default::default()
        })),
        ..Default::default()
    };
    let arrived = ClaudePty::step(&mut state, Event::AgentMessage(envelope));
    assert!(
        arrived
            .effects
            .iter()
            .any(|effect| matches!(effect, Effect::Inject { .. })),
        "handed to Claude's socket at once"
    );
    assert!(arrived.step.items.is_empty(), "{:?}", arrived.step.items);
    assert!(arrived.step.turns.is_empty());
    assert_eq!(
        arrived.step.accepted,
        [b"env-1".to_vec()],
        "accepted as it arrives, though its row waits"
    );

    let shown = ClaudePty::step(
        &mut state,
        transcript_row(serde_json::json!({
            "type": "user",
            "uuid": "u1",
            "isMeta": true,
            "origin": {"kind": "peer"},
            "sessionId": "s1",
            "timestamp": "2027-01-15T08:00:00.000Z",
            "message": {
                "role": "user",
                "content": "Another Claude session sent a message:\nlook at the diff\n\nThis came from another Claude session \u{2014} not typed by your user.",
            },
        })),
    );
    let stamps: Vec<(&str, u64)> = shown
        .step
        .items
        .iter()
        .map(|item| (item.key.as_str(), item.turn))
        .collect();
    assert_eq!(stamps, [("agent-message:656e762d31", 1)]);
    assert_eq!(shown.step.turns.len(), 1, "{:?}", shown.step.turns);
    assert_eq!(shown.step.turns[0].id, 1);
    assert!(state.shared().pending_messages().is_empty());
    let ended = ClaudePty::step(
        &mut state,
        transcript_row(serde_json::json!({
            "type": "system",
            "subtype": "turn_duration",
            "uuid": "d1",
            "durationMs": 5,
            "sessionId": "s1",
            "timestamp": "2027-01-15T08:00:00.010Z",
        })),
    );
    let record = ended
        .step
        .turns
        .iter()
        .find(|turn| turn.ended_at_ms.is_some())
        .expect("the turn ends");
    assert_eq!(record.opened_by, ["agent-message:656e762d31"]);
    assert!(ended.broken.is_none(), "{:?}", ended.broken);
}

// --- plan approval choices: Yes, Yes and switch to a named permission, Keep
// planning. The switch's permission is the one Claude's own plan menu moves
// to: auto mode where that menu offers it, accept edits where it does not.

/// The plan ask the interpreter opens on a recorded plan approval, with the
/// launch's Claude version and what the host's Claude offers changed.
fn plan_ask_on(version: &str, offered: Option<wire::Catalogue>) -> wire::PlanAsk {
    plan_ask_launched(version, |spec| spec.offered = offered)
}

/// The plan ask the interpreter opens on a recorded plan approval, with the
/// launch's Claude version and its spec changed by `launched`.
fn plan_ask_launched(version: &str, launched: impl FnOnce(&mut wire::AgentSpec)) -> wire::PlanAsk {
    use prost::Message as _;
    let mut script =
        interpret::fixture_script::<ClaudePty>(&fixtures().join("recorded_plan_reviewed.json"))
            .unwrap();
    launched(&mut script.spec);
    let (mut state, _) = ClaudePty::initial(&script.spec);
    for (_, event) in script.events {
        let Some(mut event) = event else { continue };
        if let Event::Fact(fact) = &mut event
            && fact.channel == interpret::Channel::Agent
        {
            let text = String::from_utf8(fact.payload.clone()).unwrap();
            fact.payload = text.replace("2.1.251", version).into_bytes();
        }
        let stepped = ClaudePty::step(&mut state, event);
        let plan = stepped.step.snapshot.and_then(|snapshot| {
            wire::ClaudeSnapshot::decode(snapshot.body.as_slice())
                .unwrap()
                .asks
                .into_iter()
                .find_map(|ask| match ask.body {
                    Some(wire::claude_ask::Body::Plan(plan)) => Some(plan),
                    _ => None,
                })
        });
        if let Some(plan) = plan {
            return plan;
        }
    }
    panic!("the recording opens no plan ask");
}

fn choices(plan: &wire::PlanAsk) -> Vec<wire::PlanChoice> {
    plan.choices
        .iter()
        .map(|choice| wire::PlanChoice::try_from(*choice).unwrap())
        .collect()
}

/// The host's Claude offers auto mode, as Claude 2.1.296 on Haiku 5.5 does.
fn offers_auto() -> wire::Catalogue {
    wire::Catalogue {
        permissions: vec![
            wire::OfferedPermission {
                value: "default".into(),
                normal: true,
                settable: true,
                ..Default::default()
            },
            wire::OfferedPermission {
                value: "acceptEdits".into(),
                settable: true,
                ..Default::default()
            },
            wire::OfferedPermission {
                value: "auto".into(),
                settable: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

/// Claude 2.1.296, offering auto mode, draws its plan menu as "Yes, and
/// use auto mode / Yes, manually approve edits / Tell Claude what to
/// change": no entry accepts edits. The ask offers Yes, Yes and switch to
/// auto mode, and Keep planning, and names auto as the switch's permission.
#[test]
fn a_plan_ask_where_claude_offers_auto_mode_switches_to_auto() {
    let plan = plan_ask_on("2.1.296", Some(offers_auto()));
    println!("plan ask: {plan:?} {:?}", choices(&plan));
    assert!(
        !(choices(&plan).contains(&wire::PlanChoice::StartSwitching)
            && plan.switch_permission == "acceptEdits"),
        "the ask offers to start accepting edits, which this Claude's plan menu does not have; \
         its switch moves to auto mode: {:?}",
        choices(&plan)
    );
    assert_eq!(
        choices(&plan).len(),
        3,
        "Yes, Yes and switch, Keep planning"
    );
    assert!(
        format!("{plan:?}").contains("\"auto\""),
        "the ask names auto as the permission its switch moves to: {plan:?}"
    );
}

/// Claude 2.1.251, with no auto mode, draws "Yes, auto-accept edits / Yes,
/// manually approve edits / No, keep planning". The ask offers Yes, Yes and
/// switch to accept edits, and Keep planning, and names acceptEdits as the
/// switch's permission, so a client words it from the permission rather
/// than from a fixed choice.
#[test]
fn a_plan_ask_where_claude_offers_no_auto_mode_switches_to_accept_edits() {
    let plan = plan_ask_on("2.1.251", None);
    println!("plan ask: {plan:?} {:?}", choices(&plan));
    assert_eq!(
        choices(&plan).len(),
        3,
        "Yes, Yes and switch, Keep planning"
    );
    assert_eq!(choices(&plan)[0], wire::PlanChoice::Start);
    assert_eq!(choices(&plan)[2], wire::PlanChoice::KeepPlanning);
    assert!(
        format!("{plan:?}").contains("\"acceptEdits\""),
        "the ask names acceptEdits as the permission its switch moves to: {plan:?}"
    );
}

/// Claude 2.1.296 started with bypass permissions draws its plan menu with
/// "Yes, and switch to BYPASS PERMISSIONS" first, as QA recorded on a real
/// agent. Nothing reads that menu off the screen: the switch's target
/// follows from the launch flags, so the ask names bypassPermissions even
/// where the host's Claude offers auto mode.
#[test]
fn a_plan_ask_on_claude_launched_with_bypass_permissions_switches_to_bypass() {
    let plan = plan_ask_launched("2.1.296", |spec| {
        spec.offered = Some(offers_auto());
        spec.provider_args = vec!["--permission-mode".into(), "bypassPermissions".into()];
    });
    println!("plan ask: {plan:?} {:?}", choices(&plan));
    assert_eq!(
        plan.switch_permission, "bypassPermissions",
        "the ask's switch is not the one Claude launched with bypass permissions draws"
    );
}

/// A child resumed by its parent's message types it as its first prompt,
/// labelled with its sender as a message handed over live is, and its
/// transcript's reflection of the labelled text is a row of the words.
#[test]
fn a_parents_message_that_resumes_its_child_reaches_terminal_claude_labelled() {
    use interpret::claude_pty::TerminalInput;
    use interpret::{Channel, Fact};
    use serde_json::json;
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        incarnation: 1,
        bootstrap: Some(wire::Bootstrap {
            of: Some(wire::bootstrap::Of::AgentMessage(wire::Envelope {
                id: b"m1".to_vec(),
                from: Some(wire::Sender {
                    value: Some(wire::sender::Value::Agent(wire::AgentSender {
                        name: "lead".into(),
                        ..Default::default()
                    })),
                }),
                body: Some(wire::envelope::Body::Message(wire::MessageBody {
                    text: "Pick it up again.".into(),
                    ..Default::default()
                })),
                ..Default::default()
            })),
        }),
        ..Default::default()
    };
    let labelled = "[message from agent lead]\nPick it up again.";
    let (mut state, _) = ClaudePty::initial(&spec);
    let stepped = ClaudePty::step(
        &mut state,
        Event::Fact(Fact {
            channel: Channel::Agent,
            payload: interpret::claude_pty::ready_fact(),
        }),
    );
    let typed = stepped.effects.iter().find_map(|effect| match effect {
        Effect::Terminal(TerminalInput::Prompt { text, .. }) => Some(text.clone()),
        _ => None,
    });
    assert_eq!(typed.as_deref(), Some(labelled));
    let reflected = ClaudePty::step(
        &mut state,
        Event::Fact(Fact {
            channel: Channel::Transcript,
            payload: json!({
                "type": "user", "uuid": "u1", "timestamp": "2027-01-15T08:00:00.010Z",
                "sessionId": "s1", "origin": {"kind": "human"}, "promptSource": "typed",
                "message": {"role": "user", "content": labelled},
            })
            .to_string()
            .into_bytes(),
        }),
    );
    let item = reflected
        .step
        .items
        .iter()
        .find(|item| item.input_id == b"m1")
        .expect("the message's row");
    assert_eq!(
        item.text, "Pick it up again.",
        "the row keeps the words alone"
    );
}

/// Every item terminal Claude's transcript rows give, in order.
fn items_from_rows(rows: &[serde_json::Value]) -> Vec<wire::Item> {
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        ..Default::default()
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
    let mut items = Vec::new();
    for event in ClaudePty::recording("transcript_rows", text.as_bytes()).unwrap() {
        items.extend(ClaudePty::step(&mut state, event).step.items);
    }
    items
}

/// A `!command` typed in terminal Claude's own view: Claude writes the
/// command and its output as user rows wrapped in its own markup, as QA
/// recorded on Claude 2.1.296. They are a shell step, not two prompts from
/// the person showing the markup.
#[test]
fn a_bang_command_is_a_shell_step_not_prompts_carrying_claudes_markup() {
    let row = |uuid: &str, content: &str| {
        serde_json::json!({
            "type": "user", "uuid": uuid, "timestamp": "2026-10-12T07:40:59.399Z",
            "sessionId": "s1", "isSidechain": false, "userType": "external",
            "message": {"role": "user", "content": content},
        })
    };
    let items = items_from_rows(&[
        row("u1", "<bash-input>echo bang-ran-123</bash-input>"),
        row(
            "u2",
            "<bash-stdout>bang-ran-123</bash-stdout><bash-stderr></bash-stderr>",
        ),
    ]);
    let markup: Vec<&str> = items
        .iter()
        .map(|item| item.text.as_str())
        .filter(|text| text.contains("<bash-"))
        .collect();
    assert!(
        markup.is_empty(),
        "Claude's local-command markup is shown as the person's words: {markup:?}"
    );
}

/// A slash command's output is written with terminal colour codes
/// (`/compact`, `/context`); the record keeps the words, not the codes.
#[test]
fn slash_command_output_keeps_no_terminal_colour_codes() {
    let items = items_from_rows(&[
        serde_json::json!({
            "type": "user", "uuid": "u0", "timestamp": "2026-10-12T02:32:39.946Z",
            "sessionId": "s1", "isSidechain": false, "userType": "external",
            "message": {"role": "user", "content": "<command-name>/compact</command-name>\n            <command-message>compact</command-message>\n            <command-args></command-args>"},
        }),
        serde_json::json!({
            "type": "user", "uuid": "u1", "parentUuid": "u0", "timestamp": "2026-10-12T02:32:41.386Z",
            "sessionId": "s1", "isSidechain": false, "userType": "external",
            "message": {"role": "user", "content": "<local-command-stdout>\u{1b}[2mCompacted (ctrl+o to see full summary)\u{1b}[22m</local-command-stdout>"},
        }),
    ]);
    let coded: Vec<&str> = items
        .iter()
        .map(|item| item.text.as_str())
        .filter(|text| text.contains('\u{1b}') || text.contains("[22m"))
        .collect();
    assert!(
        !items.is_empty() && coded.is_empty(),
        "the slash output carries colour codes: {coded:?} (items: {:?})",
        items.iter().map(|item| &item.text).collect::<Vec<_>>()
    );
}

/// A prompt sent with attachments is typed into terminal Claude with each
/// attachment as its element, and Claude's transcript row carries the
/// elements back. The prompt's item holds the attachments at their places,
/// as a reply's does, not the elements' raw text with the host's blob paths.
#[test]
fn a_prompt_typed_with_attachments_holds_them_not_their_elements() {
    let attachment = wire::Attachment {
        of: Some(wire::attachment::Of::File(wire::BlobRef {
            hash: vec![0xb8; 32],
            name: "a.txt".into(),
            mime: "text/plain".into(),
            size: 100,
        })),
        ..Default::default()
    };
    let path = Path::new("/home/me/agents/a/blobs").join("b8".repeat(32));
    let element = attachments::element(&attachment, Some(&path));
    let items = items_from_rows(&[serde_json::json!({
        "type": "user", "uuid": "u1", "timestamp": "2026-10-12T01:05:16.000Z",
        "sessionId": "s1", "origin": {"kind": "human"}, "promptSource": "typed",
        "message": {"role": "user", "content": format!("{element} Reply with only the word ok.")},
    })]);
    let prompt = items
        .iter()
        .find(|item| item.key == "u1")
        .expect("the prompt's item");
    assert!(
        !prompt.text.contains("<amux-attachment") && prompt.attachments == vec![attachment],
        "the prompt shows the raw element: {:?} with attachments {:?}",
        prompt.text,
        prompt.attachments
    );
}

/// A model switch reaches amux on Claude's PostModelSwitch hook, as when
/// plan mode moves Haiku 5.5 to Sonnet 5.5 (recorded on 2.1.312, source
/// auto). The snapshot names the new model then, not only once the next
/// turn's rows carry it.
#[test]
fn a_model_switch_shows_before_the_next_turn() {
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        ..Default::default()
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    let hook = |json: serde_json::Value| {
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Hook,
            payload: json.to_string().into_bytes(),
        })
    };
    let mut named = None;
    for event in [
        hook(serde_json::json!({
            "hook_event_name": "SessionStart", "source": "startup", "session_id": "s1",
            "transcript_path": "/t/s1.jsonl", "model": "claude-haiku-5-5",
        })),
        hook(serde_json::json!({
            "hook_event_name": "PostModelSwitch", "session_id": "s1",
            "transcript_path": "/t/s1.jsonl", "from_model": "claude-haiku-5-5",
            "to_model": "claude-sonnet-5-5", "requested_model": null, "source": "auto",
        })),
    ] {
        if let Some(snapshot) = ClaudePty::step(&mut state, event).step.snapshot {
            named = snapshot
                .model_name
                .clone()
                .or(snapshot.settings().model.clone())
                .or(named);
        }
    }
    assert!(
        named.as_deref().is_some_and(|name| name.contains("Sonnet")),
        "the snapshot keeps the old model after Claude switched to Sonnet 5.5: {named:?}"
    );
}

/// A subagent Claude ran in the background asks permission for a command,
/// then the main agent's turn stops with that subagent still running, as QA
/// recorded on 2.1.296 (hook order: the subagent's PermissionRequest, then
/// the main Stop listing it under background_tasks). Claude's own view
/// keeps the subagent's dialog open; amux keeps the ask open in the
/// subagent's own chat, which needs the person, while the agent itself
/// holds no ask.
#[test]
fn a_background_subagents_ask_stays_open_past_the_main_turns_stop() {
    use prost::Message as _;
    let hook = |json: serde_json::Value| {
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Hook,
            payload: json.to_string().into_bytes(),
        })
    };
    let common = serde_json::json!({
        "session_id": "s1", "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
        "prompt_id": "p1", "permission_mode": "acceptEdits",
    });
    let with = |extra: serde_json::Value| {
        let mut value = common.clone();
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        hook(value)
    };
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        ..Default::default()
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    let command = serde_json::json!({"command": "python3 -c 'import time; time.sleep(60)'", "description": "Sleep"});
    let mut last = None;
    let mut host_asks = 0;
    let mut ended = false;
    for event in [
        with(
            serde_json::json!({"hook_event_name": "SessionStart", "source": "startup", "model": "claude-haiku-5-5"}),
        ),
        with(
            serde_json::json!({"hook_event_name": "UserPromptSubmit", "prompt": "Use a subagent to sleep."}),
        ),
        with(
            serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": "Agent", "tool_use_id": "toolu_agent",
            "tool_input": {"description": "Run a 60-second sleep", "prompt": "Sleep.", "subagent_type": "general-purpose"}}),
        ),
        with(
            serde_json::json!({"hook_event_name": "PostToolUse", "tool_name": "Agent", "tool_use_id": "toolu_agent",
            "tool_input": {"description": "Run a 60-second sleep", "prompt": "Sleep.", "subagent_type": "general-purpose"},
            "tool_response": {"isAsync": true, "status": "async_launched", "agentId": "a7aebc"}}),
        ),
        with(
            serde_json::json!({"hook_event_name": "PreToolUse", "agent_id": "a7aebc", "agent_type": "general-purpose",
            "tool_name": "Bash", "tool_input": command, "tool_use_id": "toolu_bash"}),
        ),
        with(
            serde_json::json!({"hook_event_name": "PermissionRequest", "agent_id": "a7aebc", "agent_type": "general-purpose",
            "tool_name": "Bash", "tool_input": command,
            "permission_suggestions": [{"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "python3 -c 'import time; time.sleep(60)'"}], "behavior": "allow", "destination": "localSettings"}]}),
        ),
        with(
            serde_json::json!({"hook_event_name": "Stop", "stop_hook_active": false,
            "last_assistant_message": "I've started a subagent. It's still running.",
            "background_tasks": [{"id": "a7aebc", "type": "subagent", "status": "running", "description": "Run a 60-second sleep", "agent_type": "general-purpose"}]}),
        ),
    ] {
        let step = ClaudePty::step(&mut state, event).step;
        if let Some(snapshot) = &step.snapshot {
            host_asks = wire::ClaudeSnapshot::decode(snapshot.body.as_slice())
                .unwrap()
                .asks
                .len();
        }
        for part in &step.agents {
            ended |= part.end.is_some();
            if let Some(snapshot) = &part.snapshot {
                let body = wire::ClaudeSnapshot::decode(snapshot.body.as_slice()).unwrap();
                last = Some((snapshot.phase(), body.asks.len()));
            }
        }
    }
    assert_eq!(
        last,
        Some((wire::Phase::NeedsYou, 1)),
        "the subagent's ask is not open in its chat once the main turn stops"
    );
    assert!(!ended, "the main turn's stop ends the subagent");
    assert_eq!(host_asks, 0, "the agent holds its subagent's ask");
}

// --- terminal Claude's turn, permission, effort and conversation follow its
// own records: the transcript rows and the hooks, never its screen.

fn hook(json: serde_json::Value) -> Event {
    Event::Fact(interpret::Fact {
        channel: interpret::Channel::Hook,
        payload: json.to_string().into_bytes(),
    })
}

fn transcript_row(json: serde_json::Value) -> Event {
    Event::Fact(interpret::Fact {
        channel: interpret::Channel::Transcript,
        payload: json.to_string().into_bytes(),
    })
}

/// A prompt holding an attachment this build cannot read is refused with
/// its reason, and nothing is typed: Claude would lose it without a word.
#[test]
fn a_prompt_with_an_attachment_this_build_cannot_read_is_refused() {
    let (mut state, _) = started_claude();
    let input = wire::Input::new(
        b"x1".to_vec(),
        wire::ClaudePtyInput {
            of: Some(wire::claude_pty_input::Of::Prompt(wire::PromptInput {
                text: "see this".into(),
                attachments: vec![wire::Attachment {
                    of: None,
                    ..Default::default()
                }],
            })),
        },
    );
    let stepped = ClaudePty::step(&mut state, Event::Input(input));
    let [Effect::Reply { verdict, .. }] = stepped.effects.as_slice() else {
        panic!("only the refusal: {:?}", stepped.effects);
    };
    assert!(format!("{verdict:?}").contains(attachments::UNREADABLE));
}

fn prompt_input(id: &str, text: &str) -> Event {
    let input = ClaudePty::fixture_input(
        id.as_bytes().to_vec(),
        &interpret::FixtureInput::Prompt { text: text.into() },
    )
    .expect("a terminal prompt");
    Event::Input(input)
}

fn decoded(stepped: &interpret::Stepped) -> Option<(wire::Phase, wire::ClaudeSnapshot)> {
    use prost::Message as _;
    stepped.step.snapshot.as_ref().map(|snapshot| {
        (
            snapshot.phase(),
            wire::ClaudeSnapshot::decode(snapshot.body.as_slice()).unwrap(),
        )
    })
}

/// The permission the snapshot in `stepped` says the agent runs with, if
/// it has a snapshot.
fn said_permission(stepped: &interpret::Stepped) -> Option<String> {
    let snapshot = stepped.step.snapshot.as_ref()?;
    Some(snapshot.settings().permission.clone().unwrap_or_default())
}

/// Where Claude's one setting stands in its cycle: plan while it plans,
/// else its permission.
fn said_place(stepped: &interpret::Stepped) -> Option<String> {
    let snapshot = stepped.step.snapshot.as_ref()?;
    let settings = snapshot.settings();
    if settings.mode.as_deref() == Some("plan") {
        return Some("plan".into());
    }
    Some(settings.permission.clone().unwrap_or_default())
}

/// Terminal Claude on 2.1.296, launched by amux, its terminal live and its
/// session s1 started: the state and the last snapshot it gave.
fn started_claude() -> (
    interpret::claude_pty::State,
    (wire::Phase, wire::ClaudeSnapshot),
) {
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        incarnation: 1,
        ..Default::default()
    };
    let (mut state, step) = ClaudePty::initial(&spec);
    let mut last = step.snapshot.as_ref().map(|snapshot| {
        use prost::Message as _;
        (
            snapshot.phase(),
            wire::ClaudeSnapshot::decode(snapshot.body.as_slice()).unwrap(),
        )
    });
    let launch = serde_json::json!({"type": "launch"});
    for event in [
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: launch.to_string().into_bytes(),
        }),
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: interpret::claude_pty::ready_fact(),
        }),
        hook(serde_json::json!({
            "hook_event_name": "SessionStart", "source": "startup", "session_id": "s1",
            "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
            "model": "claude-opus-5-5",
        })),
    ] {
        last = decoded(&ClaudePty::step(&mut state, event)).or(last);
    }
    (state, last.expect("a snapshot"))
}

/// The user-prompt row Claude writes when it takes a typed prompt.
fn typed_row(uuid: &str, text: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "user", "uuid": uuid, "timestamp": "2026-10-12T08:00:00.000Z",
        "sessionId": "s1", "isSidechain": false, "userType": "external",
        "origin": {"kind": "human"}, "promptSource": "typed",
        "message": {"role": "user", "content": text},
    })
}

/// amux types a prompt into terminal Claude; the turn starts when Claude's
/// transcript records the prompt, not when the keys are written. A prompt
/// typed into one of Claude's own screens is never recorded, and the agent
/// must not read as working on it.
#[test]
fn a_typed_prompt_starts_the_turn_on_its_transcript_row_not_on_the_keys() {
    let (mut state, (idle, _)) = started_claude();
    let typed = ClaudePty::step(&mut state, prompt_input("p1", "hello"));
    assert!(
        typed.effects.iter().any(|effect| matches!(
            effect,
            Effect::Terminal(interpret::claude_pty::TerminalInput::Prompt { .. })
        )),
        "the prompt is typed: {:?}",
        typed.effects
    );
    let after_keys = decoded(&typed).map_or(idle, |(phase, _)| phase);
    let recorded = ClaudePty::step(&mut state, transcript_row(typed_row("u1", "hello")));
    let after_row = decoded(&recorded).map_or(after_keys, |(phase, _)| phase);
    assert_eq!(
        (after_keys, after_row),
        (wire::Phase::Idle, wire::Phase::Working),
        "the turn starts when the keys are written, before Claude records the prompt"
    );
}

/// amux cycles terminal Claude's permission from default: it knows the
/// cycle order, so the snapshot names accept edits at once, without reading
/// Claude's footer. Claude's own record of the mode comes only with the next
/// prompt.
#[test]
fn a_permission_amux_cycles_is_in_the_snapshot_at_once() {
    let (mut state, _) = started_claude();
    let mut last = None;
    for event in [
        transcript_row(serde_json::json!({
            "type": "permission-mode", "permissionMode": "default", "sessionId": "s1",
        })),
        Event::Input(wire::Input::new(
            b"k1".to_vec(),
            wire::ClaudePtyInput {
                of: Some(wire::claude_pty_input::Of::CyclePermissionMode(
                    wire::CyclePermissionMode {},
                )),
            },
        )),
    ] {
        last = said_permission(&ClaudePty::step(&mut state, event)).or(last);
    }
    assert_eq!(
        last.as_deref(),
        Some("acceptEdits"),
        "the snapshot does not name the permission amux moved Claude to"
    );
}

/// Claude's assistant rows carry the turn's effort (`"effort": "high"`) and
/// the model asked for: the snapshot names the effort from them.
#[test]
fn the_effort_comes_from_claudes_assistant_rows() {
    let (mut state, _) = started_claude();
    let mut last = None;
    for event in [
        transcript_row(typed_row("u1", "hello")),
        transcript_row(serde_json::json!({
            "type": "assistant", "uuid": "a1", "parentUuid": "u1",
            "timestamp": "2026-10-12T08:00:01.000Z", "sessionId": "s1",
            "isSidechain": false, "userType": "external",
            "effort": "high", "requestedModel": "claude-opus-5-5",
            "message": {
                "id": "msg_1", "type": "message", "role": "assistant",
                "model": "claude-opus-5-5",
                "content": [{"type": "text", "text": "hi"}],
                "stop_reason": null,
                "usage": {"input_tokens": 1, "output_tokens": 1},
            },
        })),
    ] {
        if let Some(snapshot) = ClaudePty::step(&mut state, event).step.snapshot {
            last = snapshot.settings().effort.clone();
        }
    }
    assert_eq!(
        last.as_deref(),
        Some("high"),
        "the snapshot does not name the effort Claude recorded"
    );
}

/// `/resume` typed in Claude's own view moves it to another conversation:
/// SessionStart says `resume` with that session's id. That conversation is
/// not this agent's, so a prompt through amux is refused rather than typed
/// into it.
#[test]
fn a_prompt_is_refused_while_claude_shows_a_conversation_that_is_not_this_agents() {
    let (mut state, _) = started_claude();
    ClaudePty::step(
        &mut state,
        hook(serde_json::json!({
            "hook_event_name": "SessionStart", "source": "resume", "session_id": "other",
            "prompt_id": "p9", "transcript_path": "/claude/projects/w/other.jsonl",
            "cwd": "/w", "model": "claude-opus-5-5",
        })),
    );
    let stepped = ClaudePty::step(&mut state, prompt_input("p1", "hello"));
    let typed = stepped.effects.iter().any(|effect| {
        matches!(
            effect,
            Effect::Terminal(interpret::claude_pty::TerminalInput::Prompt { .. })
        )
    });
    let replies: Vec<String> = stepped
        .effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Reply { verdict, .. } => Some(format!("{verdict:?}")),
            _ => None,
        })
        .collect();
    assert!(
        !typed && replies.iter().any(|reply| reply.contains("Rejected")),
        "the prompt went into a conversation that is not this agent's: typed {typed}, replies {replies:?}"
    );
}

/// A subagent Claude lists at the main turn's Stop is an agent of its own,
/// not one of the agent's background jobs, and terminal Claude offers no
/// way to stop it. Its SubagentStop hook is not its end either: Claude
/// fires it when the subagent's turn stops, and a continued subagent runs
/// again under the same id.
#[test]
fn a_subagent_is_no_background_job_and_its_stop_hook_does_not_end_it() {
    let (mut state, _) = started_claude();
    let common = |extra: serde_json::Value| {
        let mut value = serde_json::json!({
            "session_id": "s1", "transcript_path": "/claude/projects/w/s1.jsonl",
            "cwd": "/w", "prompt_id": "p1", "permission_mode": "default",
        });
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        hook(value)
    };
    let mut listed = Vec::new();
    let mut ended = false;
    for event in [
        common(serde_json::json!({"hook_event_name": "SubagentStart",
            "agent_id": "a7aebc", "agent_type": "general-purpose"})),
        common(
            serde_json::json!({"hook_event_name": "PermissionRequest", "agent_id": "a7aebc",
            "agent_type": "general-purpose", "tool_name": "Bash", "tool_input": {"command": "sleep 60"}}),
        ),
        common(
            serde_json::json!({"hook_event_name": "Stop", "stop_hook_active": false,
            "last_assistant_message": "Started a subagent.",
            "background_tasks": [{"id": "a7aebc", "type": "subagent", "status": "running",
                "description": "Run a 60-second sleep", "agent_type": "general-purpose"}]}),
        ),
        common(
            serde_json::json!({"hook_event_name": "SubagentStop", "stop_hook_active": false,
            "agent_id": "a7aebc", "agent_type": "general-purpose",
            "agent_transcript_path": "/claude/projects/w/s1/subagents/agent-a7aebc.jsonl",
            "last_assistant_message": "Slept."}),
        ),
    ] {
        let stepped = ClaudePty::step(&mut state, event);
        if let Some(snapshot) = &stepped.step.snapshot {
            listed.extend(snapshot.jobs.clone().unwrap_or_default().jobs);
        }
        for part in &stepped.step.agents {
            ended |= part.end.is_some();
            if let Some(snapshot) = &part.snapshot {
                listed.extend(snapshot.jobs.clone().unwrap_or_default().jobs);
            }
        }
    }
    assert!(listed.is_empty(), "a job lists the subagent: {listed:?}");
    assert!(!ended, "the SubagentStop hook ends the subagent");
}

/// A command that waited a minute for the person's approval and then ran
/// for under a second: its time runs from when it began running, which
/// Claude's PostToolUse hook gives as its duration, not from the call's
/// row, written before the ask.
#[test]
fn a_commands_time_starts_after_the_approval_it_waited_for() {
    use prost::Message as _;
    let (mut state, _) = started_claude();
    let command =
        serde_json::json!({"command": "curl -sI https://example.com", "description": "Fetch"});
    let common = |extra: serde_json::Value| {
        let mut value = serde_json::json!({
            "session_id": "s1", "transcript_path": "/claude/projects/w/s1.jsonl",
            "cwd": "/w", "prompt_id": "p1", "permission_mode": "default",
        });
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        hook(value)
    };
    // 2026-10-12T08:00:01Z, when Claude wrote the call's row.
    let called_ms = 1_791_792_001_000;
    let mut items = Vec::new();
    for event in [
        transcript_row(typed_row("u1", "fetch it")),
        common(
            serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": "Bash",
            "tool_input": command, "tool_use_id": "toolu_curl"}),
        ),
        common(
            serde_json::json!({"hook_event_name": "PermissionRequest", "tool_name": "Bash",
            "tool_input": command}),
        ),
        transcript_row(serde_json::json!({
            "type": "assistant", "uuid": "a1", "parentUuid": "u1",
            "timestamp": "2026-10-12T08:00:01.000Z", "sessionId": "s1",
            "isSidechain": false, "userType": "external",
            "message": {
                "id": "msg_1", "type": "message", "role": "assistant",
                "model": "claude-haiku-5-5",
                "content": [{"type": "tool_use", "id": "toolu_curl", "name": "Bash", "input": command}],
                "stop_reason": "tool_use",
                "usage": {"input_tokens": 1, "output_tokens": 1},
            },
        })),
        Event::Tick {
            at_ms: called_ms + 60_200,
        },
        common(
            serde_json::json!({"hook_event_name": "PostToolUse", "tool_name": "Bash",
            "tool_input": command, "tool_use_id": "toolu_curl",
            "tool_response": {"stdout": "HTTP/2 200", "stderr": "", "interrupted": false},
            "duration_ms": 194}),
        ),
        transcript_row(serde_json::json!({
            "type": "user", "uuid": "u2", "parentUuid": "a1",
            "timestamp": "2026-10-12T08:01:01.200Z", "sessionId": "s1",
            "isSidechain": false, "userType": "external",
            "message": {"role": "user", "content": [
                {"tool_use_id": "toolu_curl", "type": "tool_result", "content": "HTTP/2 200", "is_error": false}]},
            "toolUseResult": {"stdout": "HTTP/2 200", "stderr": "", "interrupted": false},
        })),
    ] {
        items.extend(ClaudePty::step(&mut state, event).step.items);
    }
    let call = items
        .iter()
        .rev()
        .filter(|item| item.key == "toolu_curl")
        .find_map(
            |item| match wire::ClaudeItem::decode(item.body.as_slice()).ok()?.kind {
                Some(wire::claude_item::Kind::Tool(tool)) => Some(tool),
                _ => None,
            },
        )
        .expect("the call's row");
    assert_eq!(
        (call.ended_at_ms, call.started_at_ms),
        (Some(called_ms + 60_200), Some(called_ms + 60_200 - 194)),
        "the command's time counts the wait for approval"
    );
}

/// Terminal Claude on a model that takes auto mode, in manual mode: the
/// catalogue names the model by alias and by the id Claude's hooks name it
/// by, as Claude 2.1.296 on Haiku 5.5 lists it.
fn claude_offering_auto() -> interpret::claude_pty::State {
    let mut catalogue = offers_auto();
    for permission in &mut catalogue.permissions {
        if permission.value == "auto" {
            permission.models = vec!["haiku".into(), "claude-haiku-5-5".into()];
        }
    }
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        incarnation: 1,
        offered: Some(catalogue),
        ..Default::default()
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    let launch = serde_json::json!({"type": "launch"});
    for event in [
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: launch.to_string().into_bytes(),
        }),
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: interpret::claude_pty::ready_fact(),
        }),
        hook(serde_json::json!({
            "hook_event_name": "SessionStart", "source": "startup", "session_id": "s1",
            "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
            "model": "claude-haiku-5-5", "permission_mode": "default",
        })),
    ] {
        ClaudePty::step(&mut state, event);
    }
    state
}

/// The decision the hook Claude waits on is handed, as JSON.
fn hook_answer(stepped: &interpret::Stepped, id: u64) -> serde_json::Value {
    stepped
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::HookAnswer { id: hook, answer } if *hook == id => {
                Some(serde_json::from_slice(answer).expect("hook output is JSON"))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no answer for hook {id}: {:?}", stepped.effects))
}

/// Claude's permission menu in manual mode, where its model takes auto
/// mode, reads Yes / Yes, and always allow … / Yes, and switch to auto mode
/// / No. The ask offers the switch as a scope moving to auto; choosing it
/// hands Claude's hook that switch, and the permission is auto at once.
#[test]
fn a_permission_ask_offers_claudes_switch_to_auto_mode() {
    let mut state = claude_offering_auto();
    let opened = ClaudePty::step(
        &mut state,
        hook(serde_json::json!({
            "hook_event_name": "PermissionRequest", "session_id": "s1",
            "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
            "permission_mode": "default", "tool_name": "Bash",
            "tool_input": {"command": "touch decided.txt"}, "amux_reply": 7,
            "permission_suggestions": [{"type": "addRules", "rules": [{"toolName": "Bash",
                "ruleContent": "touch decided.txt"}], "behavior": "allow",
                "destination": "localSettings"}],
        })),
    );
    let (_, snapshot) = decoded(&opened).expect("a snapshot");
    let ask = snapshot.asks.first().expect("the ask").clone();
    let Some(wire::claude_ask::Body::Permission(permission)) = &ask.body else {
        panic!("a permission ask: {ask:?}");
    };
    let modes: Vec<Option<String>> = permission
        .scopes
        .iter()
        .map(|grant| grant.mode.clone())
        .collect();
    assert_eq!(
        modes,
        [None, Some("auto".to_owned())],
        "the ask leaves out Claude's switch to auto mode: {permission:?}"
    );
    let answer = ClaudePty::fixture_input(
        b"a1".to_vec(),
        &interpret::FixtureInput::Answer {
            ask: ask.key.clone(),
            answer: serde_json::json!({"allow": {"scope": 1}}),
        },
    )
    .expect("an answer");
    let answered = ClaudePty::step(&mut state, Event::Input(answer));
    assert_eq!(
        hook_answer(&answered, 7)["hookSpecificOutput"]["decision"],
        serde_json::json!({
            "behavior": "allow",
            "updatedInput": {"command": "touch decided.txt"},
            "updatedPermissions": [{"type": "setMode", "mode": "auto", "destination": "session"}],
        })
    );
    assert_eq!(said_permission(&answered).as_deref(), Some("auto"));
}

/// A plan approved with its switch, where Claude offers auto mode, hands
/// Claude's hook the plan as asked and the switch to auto mode, and shows
/// the permission as auto at once: a QA
/// run saw the chat say "switched to Accept edits" while Claude ran in auto
/// mode.
#[test]
fn a_plan_approved_with_its_switch_lands_in_the_switch_it_names() {
    let mut state = claude_offering_auto();
    let opened = ClaudePty::step(
        &mut state,
        hook(serde_json::json!({
            "hook_event_name": "PermissionRequest", "session_id": "s1",
            "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
            "permission_mode": "plan", "tool_name": "ExitPlanMode",
            "tool_input": {"plan": "# Plan"}, "permission_suggestions": [], "amux_reply": 3,
        })),
    );
    let (_, snapshot) = decoded(&opened).expect("a snapshot");
    let ask = snapshot.asks.first().expect("the plan ask").clone();
    let Some(wire::claude_ask::Body::Plan(plan)) = &ask.body else {
        panic!("a plan ask: {ask:?}");
    };
    assert_eq!(plan.switch_permission, "auto");
    let answer = ClaudePty::fixture_input(
        b"a1".to_vec(),
        &interpret::FixtureInput::Answer {
            ask: ask.key.clone(),
            answer: serde_json::json!({"approve_plan": {"switching": true}}),
        },
    )
    .expect("an answer");
    let answered = ClaudePty::step(&mut state, Event::Input(answer));
    // Claude leaves a plan approved only with the plan handed back.
    assert_eq!(
        hook_answer(&answered, 3)["hookSpecificOutput"]["decision"],
        serde_json::json!({
            "behavior": "allow",
            "updatedInput": {"plan": "# Plan"},
            "updatedPermissions": [{"type": "setMode", "mode": "auto", "destination": "session"}],
        })
    );
    assert_eq!(
        said_permission(&answered).as_deref(),
        Some("auto"),
        "the permission shown is not the one the switch moved to"
    );
}

/// The permission and mode a terminal step said.
fn said_settings(stepped: &interpret::Stepped) -> (Option<String>, Option<String>) {
    let snapshot = stepped.step.snapshot.as_ref().expect("a snapshot");
    let settings = snapshot.settings();
    (settings.permission.clone(), settings.mode.clone())
}

fn some(permission: &str, mode: &str) -> (Option<String>, Option<String>) {
    (Some(permission.into()), Some(mode.into()))
}

/// Claude's own record of its permission mode, in its transcript.
fn mode_row(mode: &str) -> Event {
    transcript_row(serde_json::json!({
        "type": "permission-mode", "permissionMode": mode, "sessionId": "s1",
    }))
}

/// Claude asks, through its hook, to have plan `reply` approved.
fn plan_hook(reply: u64) -> Event {
    hook(serde_json::json!({
        "hook_event_name": "PermissionRequest", "session_id": "s1",
        "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
        "permission_mode": "plan", "tool_name": "ExitPlanMode",
        "tool_input": {"plan": "# Plan"}, "permission_suggestions": [], "amux_reply": reply,
    }))
}

/// Terminal Claude holds plan and its permission in one setting. While it
/// plans the agent reports the permission it planned under; a plan
/// approved through amux goes back to it, and one approved in Claude's own
/// terminal for another permission leaves that one remembered. Launched
/// planning, it reports the permission it was started with.
#[test]
fn terminal_claude_goes_back_to_the_permission_it_planned_under() {
    let mut state = claude_offering_auto();
    let accepting = ClaudePty::step(&mut state, mode_row("acceptEdits"));
    assert_eq!(said_settings(&accepting), some("acceptEdits", "default"));
    let planning = ClaudePty::step(&mut state, mode_row("plan"));
    assert_eq!(said_settings(&planning), some("acceptEdits", "plan"));

    // Approved through amux as it stands: back to accept edits.
    let opened = ClaudePty::step(&mut state, plan_hook(3));
    let (_, snapshot) = decoded(&opened).expect("a snapshot");
    let ask = snapshot.asks.first().expect("the plan ask").clone();
    let answer = ClaudePty::fixture_input(
        b"a1".to_vec(),
        &interpret::FixtureInput::Answer {
            ask: ask.key.clone(),
            answer: serde_json::json!({"approve_plan": {"switching": false}}),
        },
    )
    .expect("an answer");
    let answered = ClaudePty::step(&mut state, Event::Input(answer));
    assert_eq!(
        hook_answer(&answered, 3)["hookSpecificOutput"]["decision"]["updatedPermissions"],
        serde_json::json!([{"type": "setMode", "mode": "acceptEdits", "destination": "session"}]),
    );
    assert_eq!(said_settings(&answered), some("acceptEdits", "default"));

    // Into plan by the cycle key; Claude's terminal approves the plan for
    // manual approval, which is then the permission remembered.
    let cycled = ClaudePty::step(
        &mut state,
        Event::Input(wire::Input::new(
            b"k1".to_vec(),
            wire::ClaudePtyInput {
                of: Some(wire::claude_pty_input::Of::CyclePermissionMode(
                    wire::CyclePermissionMode {},
                )),
            },
        )),
    );
    assert_eq!(said_settings(&cycled), some("acceptEdits", "plan"));
    ClaudePty::step(&mut state, plan_hook(4));
    let left = ClaudePty::step(&mut state, mode_row("default"));
    let (_, snapshot) = decoded(&left).expect("a snapshot");
    assert!(snapshot.asks.is_empty(), "the plan ask stays open");
    assert_eq!(said_settings(&left), some("default", "default"));
    let planning = ClaudePty::step(&mut state, mode_row("plan"));
    assert_eq!(said_settings(&planning), some("default", "plan"));

    // Launched planning, with the permission the start chose.
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        incarnation: 1,
        provider_args: vec!["--permission-mode".into(), "plan".into()],
        config: Some(wire::EffectiveConfig {
            settings: Some(wire::AgentSettings {
                permission: Some("acceptEdits".into()),
                mode: Some("plan".into()),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    let launched = ClaudePty::step(
        &mut state,
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: serde_json::json!({"type": "launch"})
                .to_string()
                .into_bytes(),
        }),
    );
    assert_eq!(said_settings(&launched), some("acceptEdits", "plan"));
}

/// The plan's switch and Shift+Tab's cycle know auto mode the same way:
/// the plan ask switches to auto, and the cycle goes accept edits, plan,
/// auto, then back to manual, as Claude's own does.
#[test]
fn auto_mode_is_in_the_plan_switch_and_the_cycle_where_claude_offers_it() {
    let mut state = claude_offering_auto();
    let mut seen = Vec::new();
    for at in 0..4 {
        let cycled = ClaudePty::step(
            &mut state,
            Event::Input(wire::Input::new(
                format!("k{at}").into_bytes(),
                wire::ClaudePtyInput {
                    of: Some(wire::claude_pty_input::Of::CyclePermissionMode(
                        wire::CyclePermissionMode {},
                    )),
                },
            )),
        );
        seen.push((
            said_place(&cycled).expect("a snapshot"),
            said_permission(&cycled).expect("a snapshot"),
        ));
    }
    assert_eq!(
        seen,
        [
            ("acceptEdits".to_owned(), "acceptEdits".to_owned()),
            ("plan".to_owned(), "acceptEdits".to_owned()),
            ("auto".to_owned(), "auto".to_owned()),
            ("default".to_owned(), "default".to_owned()),
        ],
        "while planning, the permission shown is the one it planned under"
    );
    let opened = ClaudePty::step(
        &mut state,
        hook(serde_json::json!({
            "hook_event_name": "PermissionRequest", "session_id": "s1",
            "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
            "permission_mode": "plan", "tool_name": "ExitPlanMode",
            "tool_input": {"plan": "# Plan"}, "permission_suggestions": [],
        })),
    );
    let (_, snapshot) = decoded(&opened).expect("a snapshot");
    let plan = snapshot
        .asks
        .iter()
        .find_map(|ask| match &ask.body {
            Some(wire::claude_ask::Body::Plan(plan)) => Some(plan.clone()),
            _ => None,
        })
        .expect("the plan ask");
    assert_eq!(plan.switch_permission, "auto");
}

/// Claude starts its session only once a prompt arrives, so before then no
/// hook names its model: the one it was launched with runs, and Shift+Tab
/// already cycles through auto mode where that model takes it.
#[test]
fn before_claude_names_its_model_the_launched_one_decides_auto_mode() {
    let mut catalogue = offers_auto();
    for permission in &mut catalogue.permissions {
        if permission.value == "auto" {
            permission.models = vec!["haiku".into(), "claude-haiku-5-5".into()];
        }
    }
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        incarnation: 1,
        offered: Some(catalogue),
        provider_args: vec!["--model".into(), "haiku".into()],
        ..Default::default()
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    let launch = serde_json::json!({"type": "launch"});
    ClaudePty::step(
        &mut state,
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: launch.to_string().into_bytes(),
        }),
    );
    let mut seen = Vec::new();
    for at in 0..3 {
        let cycled = ClaudePty::step(
            &mut state,
            Event::Input(wire::Input::new(
                format!("k{at}").into_bytes(),
                wire::ClaudePtyInput {
                    of: Some(wire::claude_pty_input::Of::CyclePermissionMode(
                        wire::CyclePermissionMode {},
                    )),
                },
            )),
        );
        if let Some(place) = said_place(&cycled) {
            seen.push(place);
        }
    }
    assert_eq!(seen, ["acceptEdits", "plan", "auto"]);
}

fn typed_prompts(stepped: &interpret::Stepped) -> usize {
    stepped
        .effects
        .iter()
        .filter(|effect| {
            matches!(
                effect,
                Effect::Terminal(interpret::claude_pty::TerminalInput::Prompt { .. })
            )
        })
        .count()
}

fn turn_duration_row(uuid: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "system", "subtype": "turn_duration", "uuid": uuid,
        "timestamp": "2026-10-12T08:00:05.000Z", "sessionId": "s1",
        "isSidechain": false, "userType": "external", "durationMs": 5000,
        "messageCount": 2, "isMeta": false,
    })
}

/// A prompt amux typed is in flight until Claude records it, even though
/// the agent is not yet working on it: the next prompt waits in the queue
/// behind it rather than being typed after it, where Claude would take both
/// as one prompt.
#[test]
fn a_prompt_waits_behind_a_typed_prompt_claude_has_not_recorded() {
    let (mut state, _) = started_claude();
    let first = ClaudePty::step(&mut state, prompt_input("p1", "first"));
    assert_eq!(
        typed_prompts(&first),
        1,
        "the first prompt is typed at once"
    );

    let second = ClaudePty::step(&mut state, prompt_input("p2", "second"));
    let tick = ClaudePty::step(&mut state, Event::Tick { at_ms: 1_000 });
    assert_eq!(
        typed_prompts(&second) + typed_prompts(&tick),
        0,
        "the second prompt is typed while the first is unrecorded"
    );
    assert_eq!(
        state.shared().queue().entries().len(),
        1,
        "the second prompt waits"
    );

    let recorded = ClaudePty::step(&mut state, transcript_row(typed_row("u1", "first")));
    assert_eq!(typed_prompts(&recorded), 0, "the first prompt's turn runs");

    let ended = ClaudePty::step(&mut state, transcript_row(turn_duration_row("t1")));
    assert_eq!(
        typed_prompts(&ended),
        1,
        "the second goes once the turn ends"
    );
}

/// The ask a background subagent raised, with the main turn stopped and
/// that subagent still listed as running.
fn a_background_subagents_open_ask() -> interpret::claude_pty::State {
    let common = serde_json::json!({
        "session_id": "s1", "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
        "prompt_id": "p1", "permission_mode": "acceptEdits",
    });
    let with = |extra: serde_json::Value| {
        let mut value = common.clone();
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        hook(value)
    };
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        ..Default::default()
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    let command = serde_json::json!({"command": "sleep 60", "description": "Sleep"});
    let agent = serde_json::json!({"description": "Sleep", "prompt": "Sleep.", "subagent_type": "general-purpose"});
    for event in [
        with(
            serde_json::json!({"hook_event_name": "SessionStart", "source": "startup", "model": "claude-haiku-5-5"}),
        ),
        with(
            serde_json::json!({"hook_event_name": "UserPromptSubmit", "prompt": "Use a subagent to sleep."}),
        ),
        with(
            serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": "Agent", "tool_use_id": "toolu_agent", "tool_input": agent}),
        ),
        with(
            serde_json::json!({"hook_event_name": "PostToolUse", "tool_name": "Agent", "tool_use_id": "toolu_agent",
            "tool_input": agent, "tool_response": {"isAsync": true, "status": "async_launched", "agentId": "a7aebc"}}),
        ),
        with(
            serde_json::json!({"hook_event_name": "PreToolUse", "agent_id": "a7aebc", "agent_type": "general-purpose",
            "tool_name": "Bash", "tool_input": command, "tool_use_id": "toolu_bash"}),
        ),
        with(
            serde_json::json!({"hook_event_name": "PermissionRequest", "agent_id": "a7aebc", "agent_type": "general-purpose",
            "tool_name": "Bash", "tool_input": command}),
        ),
        with(
            serde_json::json!({"hook_event_name": "Stop", "stop_hook_active": false,
            "last_assistant_message": "Started.",
            "background_tasks": [{"id": "a7aebc", "type": "subagent", "status": "running", "description": "Sleep", "agent_type": "general-purpose"}]}),
        ),
    ] {
        ClaudePty::step(&mut state, event);
    }
    state
}

fn user_row(uuid: &str, content: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut row = serde_json::json!({
        "type": "user", "uuid": uuid, "timestamp": "2026-10-12T08:00:06.000Z", "sessionId": "s1",
        "isSidechain": false, "userType": "external",
        "message": {"role": "user", "content": content},
    });
    row.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    row
}

/// Four facts end the main thread's work in the terminal: its turn's
/// duration row, another task's notification, an interruption and a
/// prompt typed outside amux. None of them ends a subagent still running
/// in the background, so none closes the ask it raised; its own end does.
#[test]
fn a_background_subagents_ask_survives_every_end_of_the_main_threads_work() {
    use prost::Message as _;
    let open_asks = |stepped: &interpret::Stepped| {
        stepped
            .step
            .agents
            .iter()
            .find_map(|part| part.snapshot.as_ref())
            .map(|snapshot| {
                wire::ClaudeSnapshot::decode(snapshot.body.as_slice())
                    .unwrap()
                    .asks
                    .len()
            })
    };
    let notified = user_row(
        "n1",
        "<task-notification><task-id>other</task-id><status>completed</status><summary>done</summary></task-notification>",
        serde_json::json!({"origin": {"kind": "task-notification"}}),
    );
    let closing: Vec<_> = [
        ("the turn's duration row", turn_duration_row("d1")),
        ("another task's notification", notified),
        (
            "an interruption",
            user_row("i1", "[Request interrupted by user]", serde_json::json!({})),
        ),
        (
            "a prompt typed outside amux",
            user_row("t1", "and another thing", serde_json::json!({})),
        ),
    ]
    .into_iter()
    .filter(|(_, row)| {
        let mut state = a_background_subagents_open_ask();
        open_asks(&ClaudePty::step(&mut state, transcript_row(row.clone()))) == Some(0)
    })
    .map(|(what, _)| what)
    .collect();
    assert!(
        closing.is_empty(),
        "these closed the subagent's ask: {closing:?}"
    );
    let mut state = a_background_subagents_open_ask();
    let killed = user_row(
        "n2",
        "<task-notification><task-id>a7aebc</task-id><tool-use-id>toolu_agent</tool-use-id><status>killed</status><summary>stopped</summary></task-notification>",
        serde_json::json!({"origin": {"kind": "task-notification"}}),
    );
    ClaudePty::step(&mut state, transcript_row(killed));
    let drained = ClaudePty::step(
        &mut state,
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: interpret::claude_pty::subagent_drained_fact("a7aebc"),
        }),
    );
    assert_eq!(open_asks(&drained), Some(0), "its own end closes it");
    let end = drained.step.agents[0]
        .end
        .clone()
        .expect("the subagent ends");
    assert_eq!(end.cause(), wire::ExitCause::Stopped);
}

/// The notice that an organization's policy withholds amux's tools holds
/// for the incarnation the agent said so for: one launched once the
/// policy is gone reads amux's tool server as Claude reports it.
#[test]
fn a_withheld_tool_server_is_not_carried_into_the_next_incarnation() {
    use prost::Message as _;
    let failed = |step: &wire::Step| {
        let snapshot = step.snapshot.as_ref().expect("a snapshot");
        let body = wire::ClaudeSnapshot::decode(&snapshot.body[..]).unwrap();
        body.servers
            .iter()
            .any(|server| server.status == wire::ToolServerStatus::Failed as i32)
    };
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        incarnation: 1,
        ..Default::default()
    };
    let (mut state, _) = ClaudePty::initial(&spec);
    let withheld = ClaudePty::step(
        &mut state,
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: interpret::claude_pty::tools_withheld_fact(),
        }),
    );
    assert!(failed(&withheld.step), "the policy's incarnation says so");
    let next = wire::AgentSpec {
        incarnation: 2,
        ..spec
    };
    let (_, step) = ClaudePty::reincarnate(state, &next);
    assert!(!failed(&step), "the next incarnation does not");
}

/// An ask Claude 2.1.312 leaves only to a person (here a write into its
/// jobs folder, recorded live) reads Yes / No: no "don't ask again" and no
/// switch to auto mode, and its hook names no suggestion. The ask offers
/// no scope either, though the session's other asks offer the switch.
#[test]
fn an_ask_claude_leaves_to_a_person_offers_no_scope() {
    let mut state = claude_offering_auto();
    let opened = ClaudePty::step(
        &mut state,
        hook(serde_json::json!({
            "hook_event_name": "PermissionRequest", "session_id": "s1",
            "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
            "permission_mode": "default", "tool_name": "Bash",
            "tool_input": {"command": "printf note > ~/.claude/jobs/amux-note.txt",
                "description": "Write \"note\" to the amux-note file in Claude's jobs folder"},
        })),
    );
    let (_, snapshot) = decoded(&opened).expect("a snapshot");
    let ask = snapshot.asks.first().expect("the ask");
    let Some(wire::claude_ask::Body::Permission(permission)) = &ask.body else {
        panic!("a permission ask: {ask:?}");
    };
    assert!(permission.scopes.is_empty(), "{:?}", permission.scopes);
}

/// Hooks and rows travel apart, so a reply's first batch can reach amux
/// before the row of the prompt it answers. The reply is held until that
/// row lands, so it is drawn below the prompt rather than above it.
#[test]
fn a_reply_drawn_before_its_prompts_row_lands_below_the_prompt() {
    let (mut state, _) = started_claude();
    let common = |event: &str| {
        serde_json::json!({
            "hook_event_name": event, "session_id": "s1", "prompt_id": "q1",
            "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
            "permission_mode": "default",
        })
    };
    let mut submitted = common("UserPromptSubmit");
    submitted["prompt"] = "say hello".into();
    ClaudePty::step(&mut state, hook(submitted));
    let mut display = common("MessageDisplay");
    for (key, value) in [
        ("delta", serde_json::json!("Hello.\n")),
        ("final", serde_json::json!(false)),
        ("index", serde_json::json!(0)),
        ("message_id", serde_json::json!("d1")),
        ("turn_id", serde_json::json!("turn-q1")),
    ] {
        display[key] = value;
    }
    let early = ClaudePty::step(&mut state, hook(display));
    assert!(early.step.items.is_empty(), "{:?}", early.step.items);

    let landed = ClaudePty::step(
        &mut state,
        transcript_row(serde_json::json!({
            "type": "user", "uuid": "u1", "sessionId": "s1", "promptId": "q1",
            "timestamp": "2027-01-15T08:00:01.000Z", "promptSource": "typed",
            "origin": {"kind": "human"},
            "message": {"role": "user", "content": "say hello"},
        })),
    );
    let keys: Vec<&str> = landed
        .step
        .items
        .iter()
        .map(|item| item.key.as_str())
        .collect();
    assert_eq!(keys, ["u1", "stream:d1"]);
}

#[test]
fn a_reply_drawn_before_an_announced_calls_row_lands_below_the_call() {
    let (mut state, _) = started_claude();
    let common = |event: &str| {
        serde_json::json!({
            "hook_event_name": event, "session_id": "s1", "prompt_id": "q1",
            "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
            "permission_mode": "default",
        })
    };
    let command = serde_json::json!({"command": "deploy --check"});
    ClaudePty::step(
        &mut state,
        transcript_row(serde_json::json!({
            "type": "user", "uuid": "u1", "sessionId": "s1", "promptId": "q1",
            "timestamp": "2027-01-15T08:00:01.000Z", "promptSource": "typed",
            "origin": {"kind": "human"},
            "message": {"role": "user", "content": "check the deploy"},
        })),
    );
    let mut announced = common("PreToolUse");
    announced["tool_name"] = "Bash".into();
    announced["tool_input"] = command.clone();
    announced["tool_use_id"] = "toolu_1".into();
    ClaudePty::step(&mut state, hook(announced));
    // The call's PostToolUse and the next reply's lines overtake its row.
    let mut ran = common("PostToolUse");
    ran["tool_name"] = "Bash".into();
    ran["tool_input"] = command.clone();
    ran["tool_use_id"] = "toolu_1".into();
    ran["tool_response"] = serde_json::json!({"stdout": "ok", "stderr": "", "interrupted": false});
    ran["duration_ms"] = 1.into();
    ClaudePty::step(&mut state, hook(ran));
    let mut display = common("MessageDisplay");
    for (key, value) in [
        ("delta", serde_json::json!("The deploy check passed.\n")),
        ("final", serde_json::json!(true)),
        ("index", serde_json::json!(0)),
        ("message_id", serde_json::json!("d2")),
        ("turn_id", serde_json::json!("turn-q1")),
    ] {
        display[key] = value;
    }
    let early = ClaudePty::step(&mut state, hook(display));
    assert!(early.step.items.is_empty(), "{:?}", early.step.items);

    let landed = ClaudePty::step(
        &mut state,
        transcript_row(serde_json::json!({
            "type": "assistant", "uuid": "a1", "parentUuid": "u1",
            "timestamp": "2027-01-15T08:00:02.000Z", "sessionId": "s1",
            "isSidechain": false, "userType": "external",
            "message": {
                "id": "msg_1", "type": "message", "role": "assistant",
                "model": "claude-haiku-5-5",
                "content": [{"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": command}],
                "stop_reason": "tool_use",
                "usage": {"input_tokens": 1, "output_tokens": 1},
            },
        })),
    );
    let keys: Vec<&str> = landed
        .step
        .items
        .iter()
        .map(|item| item.key.as_str())
        .collect();
    assert_eq!(keys, ["toolu_1", "stream:d2"]);
}

fn first_prompt_spec() -> wire::AgentSpec {
    wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        incarnation: 1,
        bootstrap: Some(wire::Bootstrap {
            of: Some(wire::bootstrap::Of::Prompt(wire::PromptSubmission {
                input_id: b"first".to_vec(),
                prompt: Some(wire::PromptInput {
                    text: "Review the parser.".into(),
                    ..Default::default()
                }),
                continued: false,
            })),
        }),
        ..Default::default()
    }
}

/// The first frame stays a bare snapshot with nothing queued; the agent's
/// first event draws its started rule, then the prompt.
fn assert_drawn_at_once(first_frame: &wire::Step, drawn: &wire::Step) {
    assert!(first_frame.items.is_empty());
    let snapshot = first_frame.snapshot.as_ref().expect("a snapshot");
    assert_eq!(snapshot.phase(), wire::Phase::Starting);
    assert!(snapshot.queue.is_empty());
    let rows: Vec<&str> = drawn.items.iter().map(|item| item.key.as_str()).collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows[0].starts_with("boundary:"), "{rows:?}");
    assert_eq!(drawn.items[1].input_id, b"first");
    assert_eq!(drawn.items[1].text, "Review the parser.");
}

/// A first prompt is the first turn from the moment it is given: drawn while
/// Claude starts, typed once it can take it, and Claude's own record of it
/// and of its session's start add no second row or second started rule.
#[test]
fn a_first_prompt_is_drawn_while_terminal_claude_starts_and_typed_once() {
    use interpret::claude_pty::ClaudePty as Kind;
    let (mut state, first_frame) = Kind::initial(&first_prompt_spec());
    let drawn = Kind::step(&mut state, Event::Tick { at_ms: 1 });
    assert_drawn_at_once(&first_frame, &drawn.step);

    let started = Kind::step(
        &mut state,
        hook(serde_json::json!({
            "hook_event_name": "SessionStart", "source": "startup", "session_id": "s1",
            "transcript_path": "/t/s1.jsonl", "model": "m",
        })),
    );
    assert!(
        started
            .step
            .items
            .iter()
            .all(|item| !item.key.starts_with("boundary:")),
        "{:?}",
        started.step.items
    );
    let typed = started
        .effects
        .iter()
        .filter(|effect| matches!(effect, Effect::Terminal(_)))
        .count();
    assert_eq!(typed, 1, "{:?}", started.effects);

    let recorded = Kind::step(
        &mut state,
        transcript_row(serde_json::json!({
            "type": "user", "uuid": "u1", "timestamp": "2027-01-15T08:00:00.010Z",
            "sessionId": "s1", "origin": {"kind": "human"}, "promptSource": "typed",
            "message": {"role": "user", "content": "Review the parser."},
        })),
    );
    assert!(
        recorded
            .step
            .items
            .iter()
            .all(|item| item.input_id != b"first"),
        "{:?}",
        recorded.step.items
    );
    assert!(!Kind::typed_unrecorded(&state), "the prompt was reflected");
}

/// A prompt that wakes a suspended agent opens its next incarnation as a
/// new agent's first prompt opens its first: queued behind nothing, drawn
/// under the resumed rule by the incarnation's first event, typed once, and
/// the resumed session's own start adds no second rule.
#[test]
fn a_prompt_that_wakes_terminal_claude_is_drawn_at_once_and_typed_once() {
    use interpret::claude_pty::ClaudePty as Kind;
    let (mut state, _) = started_claude();
    Kind::step(&mut state, Event::Exiting(suspended()));
    let wake = wire::AgentSpec {
        incarnation: 2,
        ..first_prompt_spec()
    };
    let (mut state, first_frame) = Kind::reincarnate(state, &wake);
    let drawn = Kind::step(&mut state, Event::Tick { at_ms: 1 });
    assert_drawn_at_once(&first_frame, &drawn.step);
    assert_eq!(
        claude_boundary(&drawn.step.items[0]),
        Some(wire::BoundaryKind::Resumed)
    );

    let resumed = Kind::step(
        &mut state,
        hook(serde_json::json!({
            "hook_event_name": "SessionStart", "source": "resume", "session_id": "s1",
            "transcript_path": "/claude/projects/w/s1.jsonl", "model": "m",
        })),
    );
    assert!(
        resumed
            .step
            .items
            .iter()
            .all(|item| claude_boundary(item).is_none()),
        "{:?}",
        resumed.step.items
    );
    let typed = resumed
        .effects
        .iter()
        .filter(|effect| matches!(effect, Effect::Terminal(_)))
        .count();
    assert_eq!(typed, 1, "{:?}", resumed.effects);
}

fn suspended() -> wire::IncarnationEnd {
    wire::IncarnationEnd {
        cause: wire::ExitCause::Suspended as i32,
        detail: None,
    }
}

fn claude_boundary(item: &wire::Item) -> Option<wire::BoundaryKind> {
    use prost::Message as _;
    match wire::ClaudeItem::decode(&item.body[..]).ok()?.kind? {
        wire::claude_item::Kind::Boundary(boundary) => Some(boundary.kind()),
        _ => None,
    }
}

// --- what Claude holds, for suspension --------------------------------------
//
// The hook payloads below are cut from live recordings of Claude Code
// 2.1.325 in a terminal (2026-11-15).

fn stop_hook(extra: serde_json::Value) -> Event {
    let mut value = serde_json::json!({
        "session_id": "s1", "transcript_path": "/claude/projects/w/s1.jsonl",
        "cwd": "/w", "permission_mode": "default",
        "hook_event_name": "Stop", "stop_hook_active": false,
    });
    value
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    hook(value)
}

/// Each Stop says which wake-ups the session holds (`session_crons`), and
/// that stands until the next: one pending keeps the agent awake, an empty
/// list releases it.
#[test]
fn the_stops_session_crons_are_the_wakeups_held() {
    let (mut state, _) = started_claude();
    ClaudePty::step(
        &mut state,
        stop_hook(
            serde_json::json!({"background_tasks": [], "session_crons": [
            {"id": "2fce0b1b", "schedule": "33 20 * * *", "recurring": false, "prompt": "say woke"}]}),
        ),
    );
    assert_eq!(ClaudePty::holds(&state).wakeups, 1);
    ClaudePty::step(
        &mut state,
        stop_hook(
            serde_json::json!({"background_tasks": [], "session_crons": [
            {"id": "a5ba5d56", "schedule": "*/1 * * * *", "recurring": true, "prompt": "say tick"}]}),
        ),
    );
    assert_eq!(ClaudePty::holds(&state).wakeups, 1);
    ClaudePty::step(
        &mut state,
        stop_hook(serde_json::json!({"background_tasks": [], "session_crons": []})),
    );
    assert!(ClaudePty::holds(&state).nothing());
    // A Stop from a build that sends no list leaves the last one standing.
    ClaudePty::step(
        &mut state,
        stop_hook(serde_json::json!({"session_crons": [
            {"id": "51d76cc5", "schedule": "36 20 * * *", "recurring": false, "prompt": "say woke2"}]})),
    );
    ClaudePty::step(&mut state, stop_hook(serde_json::json!({})));
    assert_eq!(ClaudePty::holds(&state).wakeups, 1);
}

/// A background job listed at a turn's end is held until a later Stop no
/// longer lists it. A background subagent in the list is no job of the
/// agent's: it is a provider subagent, an agent of its own, which holds its
/// parent awake from its start to the task notification that ends it and
/// starts the turn reporting it.
#[test]
fn a_background_job_is_held_until_claude_reports_its_end() {
    let (mut state, _) = started_claude();
    ClaudePty::step(
        &mut state,
        stop_hook(
            serde_json::json!({"session_crons": [], "background_tasks": [
            {"id": "booanlim9", "type": "shell", "status": "running", "description": "sleep 20"}]}),
        ),
    );
    assert_eq!(ClaudePty::holds(&state).background_jobs, 1);
    ClaudePty::step(
        &mut state,
        stop_hook(serde_json::json!({"background_tasks": [], "session_crons": []})),
    );
    assert!(ClaudePty::holds(&state).nothing());

    ClaudePty::step(
        &mut state,
        stop_hook(
            serde_json::json!({"background_tasks": [{"id": "a7aebc", "type": "subagent",
            "status": "running", "description": "Run a 60-second sleep"}]}),
        ),
    );
    let held = ClaudePty::holds(&state);
    assert!(held.nothing(), "{held:?}");
}

/// A subagent's ask can come before any row of its file: it opens in the
/// subagent's own chat with no item, as the agent's own ask does before
/// its call's row lands, and points at the call once the subagent's row
/// for it is read. The agent itself holds no ask.
#[test]
fn a_subagents_ask_before_its_rows_opens_in_its_chat_and_binds_to_the_row() {
    use prost::Message as _;
    let (mut state, _) = started_claude();
    let with = |extra: serde_json::Value| {
        let mut value = serde_json::json!({
            "session_id": "s1", "transcript_path": "/claude/projects/w/s1.jsonl",
            "cwd": "/w", "prompt_id": "p1", "permission_mode": "default",
        });
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        hook(value)
    };
    let subagent_row = |row: serde_json::Value| {
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::SubagentTranscript,
            payload: row.to_string().into_bytes(),
        })
    };
    let asks = |stepped: &interpret::Stepped| {
        stepped
            .step
            .agents
            .iter()
            .find_map(|part| part.snapshot.as_ref())
            .map(|snapshot| {
                let body = wire::ClaudeSnapshot::decode(snapshot.body.as_slice()).unwrap();
                let asks: Vec<String> = body.asks.iter().map(|ask| ask.item_key.clone()).collect();
                (snapshot.phase(), asks)
            })
    };
    let command = serde_json::json!({"command": "touch done.txt"});
    for event in [
        with(
            serde_json::json!({"hook_event_name": "SubagentStart", "agent_id": "a1", "agent_type": "toucher"}),
        ),
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: interpret::claude_pty::subagent_meta_fact(
                "a1",
                serde_json::json!({"toolUseId": "toolu_agent", "description": "Touch"}),
            ),
        }),
        with(
            serde_json::json!({"hook_event_name": "PreToolUse", "agent_id": "a1", "agent_type": "toucher",
            "tool_name": "Bash", "tool_use_id": "toolu_sub", "tool_input": command}),
        ),
    ] {
        ClaudePty::step(&mut state, event);
    }
    let asked = ClaudePty::step(
        &mut state,
        with(
            serde_json::json!({"hook_event_name": "PermissionRequest", "agent_id": "a1",
            "agent_type": "toucher", "tool_name": "Bash", "tool_input": command}),
        ),
    );
    assert_eq!(
        asks(&asked),
        Some((wire::Phase::NeedsYou, vec![String::new()])),
        "the subagent's ask, with no item yet, is not open in its chat"
    );
    if let Some((_, host)) = decoded(&asked) {
        assert!(host.asks.is_empty(), "the agent holds its subagent's ask");
    }
    ClaudePty::step(
        &mut state,
        subagent_row(serde_json::json!({
            "type": "user", "uuid": "su1", "timestamp": "2026-10-12T08:00:01.000Z",
            "sessionId": "s1", "agentId": "a1", "isSidechain": true,
            "message": {"role": "user", "content": "Touch done.txt."},
        })),
    );
    let drawn = ClaudePty::step(
        &mut state,
        subagent_row(serde_json::json!({
            "type": "assistant", "uuid": "sa1", "timestamp": "2026-10-12T08:00:02.000Z",
            "sessionId": "s1", "agentId": "a1", "isSidechain": true,
            "message": {"id": "msg_1", "role": "assistant", "model": "claude-haiku-5-5",
                "content": [{"type": "tool_use", "id": "toolu_sub", "name": "Bash", "input": command}]},
        })),
    );
    assert_eq!(
        asks(&drawn),
        Some((wire::Phase::NeedsYou, vec!["toolu_sub".to_owned()])),
        "the ask does not point at its call once the call's row is read"
    );
}

/// Claude keeps one task list for a host and its subagents: a task a
/// terminal subagent creates, read from its own file, shows in the agent's
/// own task list.
#[test]
fn a_terminal_subagents_task_is_in_the_sessions_task_list() {
    let (mut state, _) = started_claude();
    let subagent_row = |row: serde_json::Value| {
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::SubagentTranscript,
            payload: row.to_string().into_bytes(),
        })
    };
    for event in [
        hook(serde_json::json!({
            "hook_event_name": "SubagentStart", "agent_id": "a1", "agent_type": "planner",
            "session_id": "s1", "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
        })),
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: interpret::claude_pty::subagent_meta_fact(
                "a1",
                serde_json::json!({"toolUseId": "toolu_agent", "description": "Plan"}),
            ),
        }),
        subagent_row(serde_json::json!({
            "type": "assistant", "uuid": "sa1", "timestamp": "2026-10-12T08:00:02.000Z",
            "sessionId": "s1", "agentId": "a1", "isSidechain": true,
            "message": {"id": "msg_1", "role": "assistant", "model": "claude-haiku-5-5",
                "content": [{"type": "tool_use", "id": "toolu_task", "name": "TaskCreate",
                    "input": {"subject": "probe from subagent", "description": "x"}}]},
        })),
    ] {
        ClaudePty::step(&mut state, event);
    }
    let created = ClaudePty::step(
        &mut state,
        subagent_row(serde_json::json!({
            "type": "user", "uuid": "su1", "timestamp": "2026-10-12T08:00:03.000Z",
            "sessionId": "s1", "agentId": "a1", "isSidechain": true,
            "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_task",
                "content": "Task #1 created successfully: probe from subagent"}]},
            "toolUseResult": {"task": {"id": "1", "subject": "probe from subagent"}},
        })),
    );
    let (_, host) = decoded(&created).expect("the agent's snapshot");
    let entries: Vec<(String, String)> = host
        .tasks
        .iter()
        .flat_map(|list| &list.entries)
        .map(|entry| (entry.id.clone(), entry.subject.clone()))
        .collect();
    assert_eq!(
        entries,
        [("1".to_owned(), "probe from subagent".to_owned())],
        "the subagent's task is not in the session's task list"
    );
}

/// Auto mode refuses a terminal subagent's call: the refusal is that
/// call's, in the subagent's chat, with the rule Claude names, whether the
/// hook comes before the call's row is read or after.
#[test]
fn auto_modes_refusal_of_a_subagents_call_is_drawn_in_its_chat() {
    use prost::Message as _;
    let (mut state, _) = started_claude();
    let with = |extra: serde_json::Value| {
        let mut value = serde_json::json!({
            "session_id": "s1", "transcript_path": "/claude/projects/w/s1.jsonl",
            "cwd": "/w", "permission_mode": "auto",
        });
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        hook(value)
    };
    let subagent_row = |row: serde_json::Value| {
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::SubagentTranscript,
            payload: row.to_string().into_bytes(),
        })
    };
    let denied = |id: &str| {
        with(
            serde_json::json!({"hook_event_name": "PermissionDenied", "agent_id": "a1",
            "agent_type": "runner", "tool_name": "Bash", "tool_input": {"command": "rm -rf x"},
            "tool_use_id": id, "reason": "deletes files"}),
        )
    };
    let call = |uuid: &str, id: &str| {
        subagent_row(serde_json::json!({
            "type": "assistant", "uuid": uuid, "timestamp": "2026-10-12T08:00:02.000Z",
            "sessionId": "s1", "agentId": "a1", "isSidechain": true,
            "message": {"id": format!("msg_{uuid}"), "role": "assistant", "model": "claude-haiku-5-5",
                "content": [{"type": "tool_use", "id": id, "name": "Bash", "input": {"command": "rm -rf x"}}]},
        }))
    };
    let result = |uuid: &str, id: &str| {
        subagent_row(serde_json::json!({
            "type": "user", "uuid": uuid, "timestamp": "2026-10-12T08:00:03.000Z",
            "sessionId": "s1", "agentId": "a1", "isSidechain": true,
            "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id,
                "is_error": true, "content": "Permission to use Bash has been denied."}]},
        }))
    };
    let mut events = vec![
        with(
            serde_json::json!({"hook_event_name": "SubagentStart", "agent_id": "a1", "agent_type": "runner"}),
        ),
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: interpret::claude_pty::subagent_meta_fact(
                "a1",
                serde_json::json!({"toolUseId": "toolu_agent", "description": "Run"}),
            ),
        }),
    ];
    // The first call is refused before its row is read; the second after.
    events.extend([
        denied("toolu_early"),
        call("sa1", "toolu_early"),
        result("su1", "toolu_early"),
    ]);
    events.extend([
        call("sa2", "toolu_late"),
        denied("toolu_late"),
        result("su2", "toolu_late"),
    ]);
    let mut calls = std::collections::BTreeMap::new();
    for event in events {
        let stepped = ClaudePty::step(&mut state, event);
        for item in &stepped.step.items {
            assert!(
                !item.key.starts_with("toolu_early") && !item.key.starts_with("toolu_late"),
                "the subagent's call is in the agent's own chat"
            );
        }
        for item in stepped.step.agents.iter().flat_map(|part| &part.items) {
            if let Ok(wire::ClaudeItem {
                kind: Some(wire::claude_item::Kind::Tool(tool)),
            }) = wire::ClaudeItem::decode(item.body.as_slice())
            {
                calls.insert(item.key.clone(), tool);
            }
        }
    }
    for id in ["toolu_early", "toolu_late"] {
        let tool = &calls[id];
        assert_eq!(
            tool.state(),
            wire::ToolState::Denied,
            "{id} is not drawn refused"
        );
        let decision = tool.decision.as_ref().expect("the refusal's decision");
        assert_eq!(decision.outcome(), wire::DecisionOutcome::Denied, "{id}");
        assert_eq!(
            decision.note, "deletes files",
            "{id} does not name the rule"
        );
    }
}

/// Every call row of the agent's own, by key, in one step: its state and
/// what it handed back.
pub(crate) fn own_calls(step: &wire::Step) -> Vec<(String, wire::ToolState, String)> {
    use prost::Message as _;
    step.items
        .iter()
        .filter_map(
            |item| match wire::ClaudeItem::decode(&item.body[..]).ok()?.kind? {
                wire::claude_item::Kind::Tool(tool) => {
                    Some((item.key.clone(), tool.state(), tool.outcome_text))
                }
                _ => None,
            },
        )
        .collect()
}

/// Each turn's end record in `frames`, by turn id, with the index of the
/// frame that carried it.
pub(crate) fn turn_ends(
    frames: &[interpret::Replayed],
) -> std::collections::BTreeMap<u64, (usize, wire::Turn)> {
    let mut ends = std::collections::BTreeMap::new();
    for (index, frame) in frames.iter().enumerate() {
        for turn in &frame.step.turns {
            if turn.ended_at_ms.is_some() {
                ends.insert(turn.id, (index, turn.clone()));
            }
        }
    }
    ends
}

/// A SendMessage that resumes a subagent in the background is that
/// subagent's continued call, and it finishes as launched: Claude's result
/// says only that it resumed (`{"success":true,"message":"Resuming agent
/// …"}`, for the model), and the call is final when its turn ends, though
/// the subagent runs on. What the subagent said is read from Claude's
/// notification at its end.
#[test]
fn the_call_that_launched_background_work_is_final_when_its_turn_ends() {
    const CALL: &str = "toolu_01FToX5ZAtVt7pWXpZtBpjTu";
    let frames =
        interpret::replay::<ClaudePty>(&fixtures().join("recorded_subagent_continued.json"))
            .unwrap();
    let ends = turn_ends(&frames);
    let mut rows = Vec::new();
    for (index, frame) in frames.iter().enumerate() {
        for item in frame.step.items.iter().filter(|item| item.key == CALL) {
            let (ended, _) = ends[&item.turn];
            assert!(
                index <= ended,
                "{CALL} written at frame {index}, after its turn's end at {ended}"
            );
        }
        rows.extend(
            own_calls(&frame.step)
                .into_iter()
                .filter(|(key, _, _)| key == CALL)
                .map(|(_, state, answer)| (state, answer)),
        );
    }
    assert!(
        rows.iter()
            .all(|(_, answer)| !answer.contains("Resuming agent")),
        "{rows:#?}"
    );
    assert_eq!(
        rows.last(),
        Some(&(wire::ToolState::Succeeded, String::new())),
        "{rows:#?}"
    );
}

/// The background notification items of `steps`, the agent's own: each
/// one's key, turn, state and text.
pub(crate) fn notifications<'a>(
    steps: impl IntoIterator<Item = &'a wire::Step>,
) -> Vec<(String, u64, wire::TaskState, String)> {
    use prost::Message as _;
    steps
        .into_iter()
        .flat_map(|step| &step.items)
        .filter_map(
            |item| match wire::ClaudeItem::decode(&item.body[..]).ok()?.kind? {
                wire::claude_item::Kind::Task(task) => {
                    Some((item.key.clone(), item.turn, task.state(), item.text.clone()))
                }
                _ => None,
            },
        )
        .collect()
}

/// Claude answers a background subagent's end with a turn of its own,
/// begun by its notification: the notification is an item of its own,
/// carrying what the subagent said, and it is that turn's first item and
/// what the turn's record names as its opener.
#[test]
fn a_background_jobs_notification_opens_the_next_turn_as_its_first_item() {
    let frames =
        interpret::replay::<ClaudePty>(&fixtures().join("recorded_subagent_continued.json"))
            .unwrap();
    let ends = turn_ends(&frames);
    let notified = notifications(frames.iter().map(|frame| &frame.step));
    let said: Vec<&str> = notified
        .iter()
        .map(|(_, _, _, text)| text.as_str())
        .collect();
    assert_eq!(said, ["ONE TWO THREE", "FOUR FIVE SIX"], "{notified:#?}");
    for (key, turn, state, _) in &notified {
        assert_eq!(*state, wire::TaskState::Completed, "{key}");
        let (_, record) = &ends[turn];
        assert_eq!(
            record.opened_by.first(),
            Some(key),
            "turn {turn}: {record:?}"
        );
        let first = frames
            .iter()
            .flat_map(|frame| &frame.step.items)
            .find(|item| item.turn == *turn)
            .map(|item| item.key.as_str());
        assert_eq!(first, Some(key.as_str()), "turn {turn}");
    }
}

/// A continued subagent's end can be read before the parent's transcript
/// row with Claude's result of the SendMessage that resumed it, its file
/// read to its end by then or not yet. Either way the call finishes as
/// launched, and how the run went is its notification's: here the first
/// run answered "ONE TWO THREE" and the continuation failed without a word.
#[test]
fn a_continuation_that_failed_before_its_result_is_read_says_so_in_its_notification() {
    const SEND: &str = "toolu_send";
    let with = |extra: serde_json::Value| {
        let mut value = serde_json::json!({
            "session_id": "s1", "transcript_path": "/claude/projects/w/s1.jsonl",
            "cwd": "/w", "prompt_id": "p1", "permission_mode": "default",
        });
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        hook(value)
    };
    let subagent_row = |row: serde_json::Value| {
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::SubagentTranscript,
            payload: row.to_string().into_bytes(),
        })
    };
    let assistant = |uuid: &str, call: &str, name: &str, input: serde_json::Value| {
        transcript_row(serde_json::json!({
            "type": "assistant", "uuid": uuid, "timestamp": "2026-10-12T08:00:01.000Z",
            "sessionId": "s1", "isSidechain": false, "userType": "external",
            "message": {
                "id": format!("msg_{uuid}"), "type": "message", "role": "assistant",
                "model": "claude-haiku-5-5",
                "content": [{"type": "tool_use", "id": call, "name": name, "input": input}],
                "stop_reason": "tool_use", "usage": {"input_tokens": 1, "output_tokens": 1},
            },
        }))
    };
    let result = |uuid: &str, call: &str, content: &str, result: serde_json::Value| {
        transcript_row(user_row(
            uuid,
            "",
            serde_json::json!({
                "message": {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": call, "content": content}]},
                "toolUseResult": result,
            }),
        ))
    };
    let notice = |uuid: &str, status: &str, body: &str| {
        transcript_row(user_row(
            uuid,
            &format!(
                "<task-notification><task-id>a1</task-id><status>{status}</status>{body}</task-notification>"
            ),
            serde_json::json!({"origin": {"kind": "task-notification"}}),
        ))
    };
    let drained = || {
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: interpret::claude_pty::subagent_drained_fact("a1"),
        })
    };
    let resumed = serde_json::json!({
        "success": true, "message": "Resuming agent a1", "resumedAgentId": "a1",
    });
    for drained_first in [true, false] {
        let (mut state, _) = started_claude();
        let (before, after) = if drained_first {
            (Some(drained()), None)
        } else {
            (None, Some(drained()))
        };
        let mut rows = Vec::new();
        let mut notified = Vec::new();
        for event in [
        with(
            serde_json::json!({"hook_event_name": "SubagentStart", "agent_id": "a1", "agent_type": "counter"}),
        ),
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: interpret::claude_pty::subagent_meta_fact(
                "a1",
                serde_json::json!({"toolUseId": "toolu_agent", "description": "Count"}),
            ),
        }),
        assistant(
            "a1",
            "toolu_agent",
            "Agent",
            serde_json::json!({"description": "Count", "prompt": "Count.", "subagent_type": "counter"}),
        ),
        result(
            "r1",
            "toolu_agent",
            "Async agent launched successfully.",
            serde_json::json!({"isAsync": true, "status": "async_launched", "agentId": "a1"}),
        ),
        subagent_row(serde_json::json!({
            "type": "assistant", "uuid": "sa1", "timestamp": "2026-10-12T08:00:02.000Z",
            "sessionId": "s1", "agentId": "a1", "isSidechain": true,
            "message": {"id": "msg_s1", "role": "assistant", "model": "claude-haiku-5-5",
                "content": [{"type": "text", "text": "ONE TWO THREE"}]},
        })),
        notice(
            "n1",
            "completed",
            "<tool-use-id>toolu_agent</tool-use-id><summary>done</summary><result>ONE TWO THREE</result>",
        ),
        // The parent's model continues it; the subagent fails at once, and
        // its end is read before Claude's result of the SendMessage.
        assistant(
            "a2",
            SEND,
            "SendMessage",
            serde_json::json!({"to": "a1", "message": "Please go on."}),
        ),
        with(
            serde_json::json!({"hook_event_name": "SubagentStart", "agent_id": "a1", "agent_type": "counter"}),
        ),
        notice(
            "n2",
            "failed",
            "<tool-use-id>toolu_agent</tool-use-id><summary>API Error: overloaded</summary>",
        ),
    ]
    .into_iter()
    .chain(before)
    .chain([result("r2", SEND, &resumed.to_string(), resumed.clone())])
    .chain(after)
    {
        let stepped = ClaudePty::step(&mut state, event);
        rows.extend(
            own_calls(&stepped.step)
                .into_iter()
                .filter(|(key, _, _)| key == SEND)
                .map(|(_, state, answer)| (state, answer)),
        );
        notified.extend(
            notifications([&stepped.step])
            .into_iter()
            .map(|(_, _, state, text)| (state, text)),
        );
    }
        assert_eq!(
            rows.last(),
            Some(&(wire::ToolState::Succeeded, String::new())),
            "drained before the result: {drained_first}; {rows:#?}"
        );
        assert_eq!(
            notified,
            [
                (wire::TaskState::Completed, "ONE TWO THREE".to_owned()),
                (wire::TaskState::Failed, "API Error: overloaded".to_owned()),
            ],
            "drained before the result: {drained_first}"
        );
    }
}

/// What the checkpoint holds of subagents: the records of those running,
/// and the finished ones a SendMessage that continued them still waits on.
fn subagents_held(state: &interpret::claude_pty::State) -> (Vec<String>, Vec<String>) {
    let state = serde_json::to_value(state).unwrap();
    let running = state["subagents"]
        .as_object()
        .map(|held| held.keys().cloned().collect())
        .unwrap_or_default();
    let ended = state["ended_continued"]
        .as_array()
        .map(|held| {
            held.iter()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    (running, ended)
}

/// Nothing of a finished subagent stays in the checkpoint. Its parent's
/// model continuing it with SendMessage starts it again as the same agent,
/// under the SendMessage call in the agent's chat, which opens its chat.
/// The notice of the continued run can be read before Claude's result of
/// that call: the subagent's id is kept only until that result settles the
/// call, as launched.
#[test]
fn a_continuation_after_its_record_is_gone_links_and_lets_go_once_settled() {
    const SEND: &str = "toolu_send";
    let with = |extra: serde_json::Value| {
        let mut value = serde_json::json!({
            "session_id": "s1", "transcript_path": "/claude/projects/w/s1.jsonl",
            "cwd": "/w", "prompt_id": "p1", "permission_mode": "default",
        });
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        hook(value)
    };
    let assistant = |uuid: &str, call: &str, name: &str, input: serde_json::Value| {
        transcript_row(serde_json::json!({
            "type": "assistant", "uuid": uuid, "timestamp": "2026-10-12T08:00:01.000Z",
            "sessionId": "s1", "isSidechain": false, "userType": "external",
            "message": {
                "id": format!("msg_{uuid}"), "type": "message", "role": "assistant",
                "model": "claude-haiku-5-5",
                "content": [{"type": "tool_use", "id": call, "name": name, "input": input}],
                "stop_reason": "tool_use", "usage": {"input_tokens": 1, "output_tokens": 1},
            },
        }))
    };
    let result = |uuid: &str, call: &str, content: &str, result: serde_json::Value| {
        transcript_row(user_row(
            uuid,
            "",
            serde_json::json!({
                "message": {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": call, "content": content}]},
                "toolUseResult": result,
            }),
        ))
    };
    let notice = |uuid: &str, status: &str, body: &str| {
        transcript_row(user_row(
            uuid,
            &format!(
                "<task-notification><task-id>a1</task-id><status>{status}</status>{body}</task-notification>"
            ),
            serde_json::json!({"origin": {"kind": "task-notification"}}),
        ))
    };
    let subagent_said = |uuid: &str, text: &str| {
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::SubagentTranscript,
            payload: serde_json::json!({
                "type": "assistant", "uuid": uuid, "timestamp": "2026-10-12T08:00:02.000Z",
                "sessionId": "s1", "agentId": "a1", "isSidechain": true,
                "message": {"id": format!("msg_{uuid}"), "role": "assistant",
                    "model": "claude-haiku-5-5", "content": [{"type": "text", "text": text}]},
            })
            .to_string()
            .into_bytes(),
        })
    };
    let subagent_start = || {
        with(
            serde_json::json!({"hook_event_name": "SubagentStart", "agent_id": "a1", "agent_type": "counter"}),
        )
    };
    let send_row = |stepped: &interpret::Stepped| {
        use prost::Message as _;
        stepped.step.items.iter().rev().find_map(|item| {
            match wire::ClaudeItem::decode(&item.body[..]).ok()?.kind? {
                wire::claude_item::Kind::Tool(tool) if item.key == SEND => Some(tool),
                _ => None,
            }
        })
    };
    let child = interpret::subagent_id(b"agent", "a1");

    let (mut state, _) = started_claude();
    for event in [
        subagent_start(),
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::Agent,
            payload: interpret::claude_pty::subagent_meta_fact(
                "a1",
                serde_json::json!({"toolUseId": "toolu_agent", "description": "Count"}),
            ),
        }),
        assistant(
            "a1",
            "toolu_agent",
            "Agent",
            serde_json::json!({"description": "Count", "prompt": "Count.", "subagent_type": "counter"}),
        ),
        result(
            "r1",
            "toolu_agent",
            "Async agent launched successfully.",
            serde_json::json!({"isAsync": true, "status": "async_launched", "agentId": "a1"}),
        ),
        subagent_said("sa1", "ONE TWO THREE"),
        notice(
            "n1",
            "completed",
            "<tool-use-id>toolu_agent</tool-use-id><summary>done</summary><result>ONE TWO THREE</result>",
        ),
    ] {
        ClaudePty::step(&mut state, event);
    }
    assert_eq!(
        subagents_held(&state),
        (vec![], vec![]),
        "the finished subagent is gone"
    );

    ClaudePty::step(
        &mut state,
        assistant(
            "a2",
            SEND,
            "SendMessage",
            serde_json::json!({"to": "a1", "message": "Please go on."}),
        ),
    );
    let continued = ClaudePty::step(&mut state, subagent_start());
    assert!(continued.broken.is_none(), "{:?}", continued.broken);
    let part = continued
        .step
        .agents
        .iter()
        .find(|part| part.agent_id == child)
        .expect("the same agent's part");
    let start = part.start.clone().expect("it starts again");
    assert_eq!(start.provider_child_id, "a1");
    assert_eq!(start.call_key, SEND);
    assert_eq!(start.call_agent_id, b"agent");
    assert_eq!(
        send_row(&continued).map(|tool| tool.child_agent_id),
        Some(child.clone()),
        "the SendMessage opens its chat in the start's step"
    );

    // Its end is read before Claude's result of the SendMessage.
    for event in [
        subagent_said("sa2", "FOUR FIVE SIX"),
        notice(
            "n2",
            "completed",
            "<tool-use-id>toolu_send</tool-use-id><summary>done</summary><result>FOUR FIVE SIX</result>",
        ),
    ] {
        let stepped = ClaudePty::step(&mut state, event);
        assert!(stepped.broken.is_none(), "{:?}", stepped.broken);
    }
    assert_eq!(
        subagents_held(&state),
        (vec![], vec!["a1".to_owned()]),
        "only its id, while the SendMessage waits"
    );
    let resumed = serde_json::json!({
        "success": true, "message": "Resuming agent a1", "resumedAgentId": "a1",
    });
    let settled = ClaudePty::step(
        &mut state,
        result("r2", SEND, &resumed.to_string(), resumed),
    );
    let row = send_row(&settled).expect("the SendMessage settles");
    assert_eq!(
        (row.state(), row.outcome_text.as_str(), row.child_agent_id),
        (wire::ToolState::Succeeded, "", child)
    );
    assert_eq!(subagents_held(&state), (vec![], vec![]));
}

/// A subagent's row that comes after its end, once nothing of it is kept,
/// draws nothing, and starts nothing.
#[test]
fn a_late_row_of_a_finished_subagent_draws_nothing() {
    let (mut state, _) = started_claude();
    let hook_start = hook(serde_json::json!({
        "hook_event_name": "SubagentStart", "agent_id": "a1", "agent_type": "counter",
        "session_id": "s1", "transcript_path": "/claude/projects/w/s1.jsonl", "cwd": "/w",
    }));
    let row = |uuid: &str, text: &str| {
        Event::Fact(interpret::Fact {
            channel: interpret::Channel::SubagentTranscript,
            payload: serde_json::json!({
                "type": "assistant", "uuid": uuid, "timestamp": "2026-10-12T08:00:02.000Z",
                "sessionId": "s1", "agentId": "a1", "isSidechain": true,
                "message": {"id": format!("msg_{uuid}"), "role": "assistant",
                    "model": "claude-haiku-5-5", "content": [{"type": "text", "text": text}]},
            })
            .to_string()
            .into_bytes(),
        })
    };
    for event in [
        hook_start,
        row("sa1", "DONE"),
        transcript_row(user_row(
            "n1",
            "<task-notification><task-id>a1</task-id><status>completed</status><summary>done</summary><result>DONE</result></task-notification>",
            serde_json::json!({"origin": {"kind": "task-notification"}}),
        )),
    ] {
        ClaudePty::step(&mut state, event);
    }
    assert_eq!(subagents_held(&state), (vec![], vec![]));
    let late = ClaudePty::step(&mut state, row("sa2", "AFTER"));
    assert!(late.step.agents.is_empty(), "{:?}", late.step.agents);
}
