//! The reader of Codex's own rollout files.

use codex_protocol::rollout::{Driver, Opening, RolloutTurn, opening, turns};

fn meta(source: &str, thread_source: &str) -> String {
    format!(
        r#"{{"timestamp":"2026-12-01T10:00:00.000Z","type":"session_meta","payload":{{"id":"t1","cwd":"/work/app","originator":"codex_cli_rs","source":{source},"thread_source":"{thread_source}","forked_from_id":null}}}}"#
    )
}

const EVENTS: &str = r#"
{"timestamp":"2026-12-01T10:00:01.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"u1","content":[{"type":"text","text":"  Tidy the parser  "}]}}}
{"timestamp":"2026-12-01T10:00:02.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"a1","text":"Done."}}}
not json
{"timestamp":"2026-12-01T10:05:00.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"u2","content":[{"type":"text","text":"And the tests"}]}}}
{"timestamp":"2026-12-01T10:06:00.000Z","type":"response_item","payload":{"type":"message","role":"assistant"}}"#;

#[test]
fn a_person_s_chat_opens_at_its_first_prompt() {
    let log = meta(r#""cli""#, "user") + EVENTS;
    assert_eq!(
        opening(log.as_bytes()),
        Some(Opening {
            folder: "/work/app".into(),
            driver: Driver::Person,
            originator: Some("codex_cli_rs".into()),
            first_prompt: "Tidy the parser".into(),
        })
    );
}

#[test]
fn exec_is_a_script_and_a_subagent_source_is_a_subagent() {
    for (source, thread, driver) in [
        (r#""exec""#, "user", Driver::Script),
        (r#"{"subagent":"review"}"#, "subagent", Driver::Subagent),
        (r#""vscode""#, "user", Driver::Person),
    ] {
        let log = meta(source, thread) + EVENTS;
        assert_eq!(opening(log.as_bytes()).unwrap().driver, driver, "{source}");
    }
}

#[test]
fn a_rollout_without_its_session_or_a_prompt_is_no_chat() {
    assert_eq!(opening(EVENTS.trim_start().as_bytes()), None);
    assert_eq!(opening(meta(r#""cli""#, "user").as_bytes()), None);
    assert_eq!(opening("".as_bytes()), None);
}

/// A turn keeps its final answer over what Codex said on the way and after,
/// and a turn the person went back on is gone.
#[test]
fn turns_are_prompts_and_final_answers() {
    let user = |text: &str| {
        format!(
            r#"{{"timestamp":"2026-12-01T10:00:01.000Z","type":"event_msg","payload":{{"type":"item_completed","item":{{"type":"UserMessage","content":[{{"type":"text","text":"{text}"}}]}}}}}}"#
        )
    };
    let agent = |phase: &str, text: &str| {
        format!(
            r#"{{"type":"event_msg","payload":{{"type":"item_completed","item":{{"type":"AgentMessage","phase":"{phase}","content":[{{"type":"Text","text":"{text}"}}]}}}}}}"#
        )
    };
    let log = [
        meta(r#""cli""#, "user"),
        user("Tidy the parser"),
        agent("commentary", "Reading it"),
        agent("final_answer", "Done."),
        agent("commentary", "One more look"),
        user("Wrong idea"),
        agent("final_answer", "OK."),
        r#"{"type":"event_msg","payload":{"type":"thread_rolled_back","num_turns":1}}"#.to_owned(),
        user("And the tests"),
        agent("commentary", "Running them"),
    ]
    .join("\n");
    let turn = |prompt: &str, reply: &str| RolloutTurn {
        prompt: prompt.into(),
        reply: reply.into(),
        at_ms: 1_796_119_201_000,
    };
    assert_eq!(
        turns(log.as_bytes()),
        [
            turn("Tidy the parser", "Done."),
            turn("And the tests", "Running them"),
        ]
    );
}
