//! The reader of Codex's own rollout files.

use codex_protocol::rollout::{Driver, RolloutFacts, facts};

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
fn a_person_s_chat_counts_its_prompts() {
    let log = meta(r#""cli""#, "user") + EVENTS;
    assert_eq!(
        facts(log.as_bytes()),
        Some(RolloutFacts {
            session: "t1".into(),
            folder: "/work/app".into(),
            driver: Driver::Person,
            originator: Some("codex_cli_rs".into()),
            forked: false,
            prompts: 2,
            first_prompt: Some("Tidy the parser".into()),
            last_active_ms: 1_796_119_560_000,
        })
    );
}

#[test]
fn exec_is_a_script_and_a_subagent_source_is_a_subagent() {
    let exec = facts((meta(r#""exec""#, "user") + EVENTS).as_bytes()).unwrap();
    assert_eq!(exec.driver, Driver::Script);
    let review = facts(meta(r#"{"subagent":"review"}"#, "subagent").as_bytes()).unwrap();
    assert_eq!(review.driver, Driver::Subagent);
    let desktop = facts(meta(r#""vscode""#, "user").as_bytes()).unwrap();
    assert_eq!(desktop.driver, Driver::Person);
}

#[test]
fn a_file_that_does_not_start_with_the_session_is_not_read() {
    assert_eq!(facts(EVENTS.trim_start().as_bytes()), None);
    assert_eq!(facts("".as_bytes()), None);
}
