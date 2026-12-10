//! The minimal reader of Claude Code's own session log.

use claude_protocol::session_log::{LogFacts, LoggedTurn, facts, turns};

    const LOG: &str = r#"{"type":"user","sessionId":"s1","cwd":"/work/app","entrypoint":"cli","timestamp":"2026-12-01T10:00:00.000Z","isSidechain":false,"isMeta":true,"message":{"role":"user","content":"Caveat: added by Claude"}}
{"type":"user","sessionId":"s1","cwd":"/work/app","entrypoint":"cli","timestamp":"2026-12-01T10:00:01.000Z","isSidechain":false,"message":{"role":"user","content":"Remember the word lantern"}}
{"type":"assistant","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:02.000Z","isSidechain":false,"message":{"id":"m1","content":[{"type":"thinking","thinking":"hm"}]}}
{"type":"assistant","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:03.000Z","isSidechain":false,"message":{"id":"m1","content":[{"type":"text","text":"Let me look."}]}}
{"type":"assistant","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:03.500Z","isSidechain":false,"message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Read","input":{}}]}}
{"type":"user","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:04.000Z","isSidechain":false,"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"x"}]}}
{"type":"assistant","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:05.000Z","isSidechain":false,"message":{"id":"m2","content":[{"type":"text","text":"Noted: lantern."}]}}
{"type":"assistant","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:05.100Z","isSidechain":false,"message":{"id":"m2","content":[{"type":"text","text":"Anything else?"}]}}
{"type":"user","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T10:00:06.000Z","isSidechain":true,"message":{"role":"user","content":"a subagent's prompt"}}
{"type":"ai-title","sessionId":"s1","aiTitle":"Remembering a word"}
not json at all
{"type":"some-new-row","sessionId":"s1","whatever":[1,2,3]}
{"type":"user","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T11:00:00.000Z","isSidechain":false,"message":{"role":"user","content":[{"type":"text","text":"<command-name>/clear</command-name>"}]}}
{"type":"user","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T11:00:01.000Z","isSidechain":false,"isCompactSummary":true,"message":{"role":"user","content":"This session is being continued"}}
{"type":"user","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T11:00:02.000Z","isSidechain":false,"message":{"role":"user","content":[{"type":"text","text":"What was the word?"},{"type":"image","source":{}}]}}
{"type":"assistant","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T11:00:03.000Z","isSidechain":false,"message":{"id":"m3","content":[{"type":"text","text":"Lantern."}]}}
{"type":"user","sessionId":"s1","cwd":"/work/app","timestamp":"2026-12-01T11:00:04.000Z","isSidechain":false,"message":{"role":"user","content":"half a line"#;

    #[test]
    fn turns_keep_prompts_and_the_last_reply_text() {
        let turns = turns(LOG.as_bytes());
        assert_eq!(
            turns,
            vec![
                LoggedTurn {
                    prompt: "Remember the word lantern".into(),
                    reply: "Noted: lantern.\n\nAnything else?".into(),
                    at_ms: 1_796_119_201_000,
                },
                LoggedTurn {
                    prompt: "What was the word?".into(),
                    reply: "Lantern.".into(),
                    at_ms: 1_796_122_802_000,
                },
            ]
        );
    }

    #[test]
    fn facts_count_prompts_and_take_claudes_title() {
        let facts = facts(LOG.as_bytes()).unwrap();
        assert_eq!(
            facts,
            LogFacts {
                session: "s1".into(),
                folder: "/work/app".into(),
                last_active_ms: 1_796_122_803_000,
                prompts: 2,
                sidechain: true,
                interactive: true,
                title: "Remembering a word".into(),
            }
        );
    }

    #[test]
    fn an_sdk_session_is_not_interactive_and_titles_from_its_prompt() {
        let log = r#"{"type":"user","sessionId":"s2","cwd":"/w","entrypoint":"sdk-cli","timestamp":"2026-12-01T10:00:00Z","message":{"content":"\n  Fix the build\nthen test"}}"#;
        let facts = facts(log.as_bytes()).unwrap();
        assert!(!facts.interactive);
        assert_eq!(facts.prompts, 1);
        assert_eq!(facts.title, "Fix the build");
        assert_eq!(facts.last_active_ms, 1_796_119_200_000);
    }

    #[test]
    fn a_file_with_no_session_rows_has_no_facts() {
        assert_eq!(facts(r#"{"type":"summary","summary":"x"}"#.as_bytes()), None);
        assert_eq!(facts("".as_bytes()), None);
    }

    #[test]
    fn a_long_title_is_cut_on_a_character() {
        let log = format!(
            r#"{{"type":"user","sessionId":"s","cwd":"/w","message":{{"content":"{}"}}}}"#,
            "é".repeat(100)
        );
        let title = facts(log.as_bytes()).unwrap().title;
        assert_eq!(title.chars().count(), 81);
        assert!(title.ends_with('…'));
    }
