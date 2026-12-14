//! The minimal reader of Claude Code's own session log.

use claude_protocol::session_log::{LoggedTurn, Opening, opening, title, turns};

const LOG: &str = r#"{"type":"user","uuid":"u1","sessionId":"s1","cwd":"/work/app","entrypoint":"cli","timestamp":"2026-12-01T10:00:00.000Z","isSidechain":false,"isMeta":true,"message":{"role":"user","content":"Caveat: added by Claude"}}
{"type":"user","uuid":"u2","sessionId":"s1","cwd":"/work/app","entrypoint":"cli","timestamp":"2026-12-01T10:00:01.000Z","isSidechain":false,"message":{"role":"user","content":"Remember the word lantern"}}
{"type":"assistant","uuid":"u3","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:02.000Z","isSidechain":false,"message":{"id":"m1","content":[{"type":"thinking","thinking":"hm"}]}}
{"type":"assistant","uuid":"u4","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:03.000Z","isSidechain":false,"message":{"id":"m1","content":[{"type":"text","text":"Let me look."}]}}
{"type":"assistant","uuid":"u5","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:03.500Z","isSidechain":false,"message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Read","input":{}}]}}
{"type":"user","uuid":"u6","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:04.000Z","isSidechain":false,"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"x"}]}}
{"type":"assistant","uuid":"u7","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:05.000Z","isSidechain":false,"message":{"id":"m2","content":[{"type":"text","text":"Noted: lantern."}]}}
{"type":"assistant","uuid":"u8","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:05.100Z","isSidechain":false,"message":{"id":"m2","content":[{"type":"text","text":"Anything else?"}]}}
{"type":"user","uuid":"u9","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:06.000Z","isSidechain":true,"message":{"role":"user","content":"a subagent's prompt"}}
{"type":"ai-title","sessionId":"s1","aiTitle":"Remembering a word"}
not json at all
{"type":"some-new-row","sessionId":"s1","whatever":[1,2,3]}
{"type":"user","uuid":"u10","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T11:00:00.000Z","isSidechain":false,"message":{"role":"user","content":[{"type":"text","text":"<command-name>/clear</command-name>"}]}}
{"type":"user","uuid":"u11","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T11:00:01.000Z","isSidechain":false,"isCompactSummary":true,"message":{"role":"user","content":"This session is being continued"}}
{"type":"user","uuid":"u12","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T11:00:02.000Z","isSidechain":false,"message":{"role":"user","content":[{"type":"text","text":"What was the word?"},{"type":"image","source":{}}]}}
{"type":"assistant","uuid":"u13","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T11:00:03.000Z","isSidechain":false,"message":{"id":"m3","content":[{"type":"text","text":"Lantern."}]}}
{"type":"user","uuid":"u14","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T11:00:04.000Z","isSidechain":false,"message":{"role":"user","content":"half a line"#;

#[test]
fn turns_keep_prompts_and_the_last_reply_text() {
    let logged = turns(LOG.as_bytes());
    assert_eq!(
        logged.turns,
        vec![
            LoggedTurn {
                prompt: "Remember the word lantern".into(),
                reply: "Noted: lantern.\n\nAnything else?".into(),
                at_ms: 1_796_119_201_000,
                ended_at_ms: 1_796_119_205_100,
            },
            LoggedTurn {
                prompt: "What was the word?".into(),
                reply: "Lantern.".into(),
                at_ms: 1_796_122_802_000,
                ended_at_ms: 1_796_122_803_000,
            },
        ]
    );
    // The half line after it is a row Claude was still writing.
    assert_eq!(logged.last_message.as_deref(), Some("u13"));
}

#[test]
fn a_chat_opens_at_its_first_prompt_and_takes_claudes_title() {
    assert_eq!(
        opening(LOG.as_bytes()),
        Some(Opening {
            folder: "/work/app".into(),
            interactive: true,
            first_prompt: "Remember the word lantern".into(),
        })
    );
    assert_eq!(title(LOG.as_bytes()).as_deref(), Some("Remembering a word"));
    // Read from inside a character, as a log's end alone can be.
    let mut end = "é\n".as_bytes()[1..].to_vec();
    end.extend(LOG.as_bytes());
    assert_eq!(title(&end[..]).as_deref(), Some("Remembering a word"));
}

#[test]
fn an_sdk_session_is_not_interactive() {
    let log = r#"{"type":"user","sessionId":"s2","cwd":"/w","entrypoint":"sdk-cli","timestamp":"2026-12-01T10:00:00Z","message":{"content":"Fix the build"}}"#;
    assert!(!opening(log.as_bytes()).unwrap().interactive);
    assert_eq!(title(log.as_bytes()), None);
}

/// A log of nothing but a subagent's rows, or of none this reader knows, is
/// no chat.
#[test]
fn a_log_without_a_prompt_has_no_opening() {
    for log in [
        "",
        r#"{"type":"summary","summary":"x"}"#,
        r#"{"type":"user","cwd":"/w","entrypoint":"cli","isSidechain":true,"message":{"content":"look around"}}"#,
    ] {
        assert_eq!(opening(log.as_bytes()), None, "{log}");
    }
}
