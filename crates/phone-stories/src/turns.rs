//! A chat's rows of every kind, and everything an agent can ask.

use app_core::composer::ComposerAct;
use app_core::feed::FeedAct;
use app_core::message::MessageAct;
use app_core::{Act, RowKind};
use serde_json::{Value, json};
use ui_format::{AttachmentView, ProsePart};
use wire::{ByteKey, claude_ask};

use crate::pocket::{ChatPocket, Scene, Screens, said};

pub const SCENES: &[Scene] = &[steps, markdown, attachments, asks];

impl ChatPocket {
    fn says(&self, fact: Value) {
        self.studio.says(&self.agent, fact);
    }

    /// The agent starts a tool, and it runs until it is said to have
    /// returned.
    fn runs(&mut self, id: &str, name: &str, input: Value) {
        self.says(json!({"type": "tool", "id": id, "name": name, "input": input}));
        self.p.w.settle();
    }

    /// The tool returns after `ms`, having printed `output`.
    fn ran(&mut self, id: &str, output: &str, failed: bool, ms: i64) {
        self.p.w.advance(ms);
        self.says(json!({"type": "tool_result", "id": id, "output": output, "is_error": failed}));
        self.p.w.settle();
    }

    fn step(&mut self, id: &str, name: &str, input: Value, output: &str) {
        self.runs(id, name, input);
        self.ran(id, output, false, 1_200);
    }

    fn feed(&mut self, act: FeedAct) {
        let chat = self.chat.clone();
        self.go(Act::Feed(chat, act));
    }

    /// The agent asks one thing, in a chat of its own.
    fn asked(ask: claude_ask::Body) -> Self {
        let mut chat = Self::open("relay-flake");
        chat.say("Fix the flaky relay test.");
        chat.agent_does(&[said("I’ll start with the test and the last few CI logs.")]);
        chat.studio.agent_asks(&chat.agent, "ask", ask);
        chat.p.w.settle();
        assert!(chat.p.app.screen().chats[&chat.chat].asks.is_some());
        chat
    }
}

/// A turn that did a bit of everything, and one under way.
fn steps(screens: &Screens) {
    let mut chat = ChatPocket::open("journal-tests");
    chat.say("Make the journal’s tests pass.");
    chat.agent_does(&[said("I’ll look at what the writer does first.")]);
    let read = json!({"file_path": "crates/journal/src/writer.rs"});
    chat.step("t1", "Read", read, "");
    let search = json!({"pattern": "ROTATE_AT"});
    let found = "crates/journal/src/writer.rs:18:const ROTATE_AT: u64 = 64 << 20;";
    chat.step("t2", "Grep", search, found);
    let tests =
        json!({"command": "cargo test -p journal", "description": "Run the journal’s tests"});
    chat.runs("t3", "Bash", tests);
    let lines = (1..=48).map(|n| format!("test writer::case_{n:02} ... ok\n"));
    let failed = "test writer::rotates ... FAILED\n\ntest result: FAILED. 48 passed; 1 failed\n";
    let output: String = lines.chain([failed.to_owned()]).collect();
    chat.ran("t3", &output, true, 51_000);
    chat.agent_does(&[said("The writer rotates one byte too late.")]);
    let edit = json!({
        "file_path": "crates/journal/src/writer.rs",
        "old_string": "        if self.len > ROTATE_AT {\n            self.rotate()?;\n        }",
        "new_string": "        if self.len >= ROTATE_AT {\n            self.sync()?;\n            self.rotate()?;\n        }",
    });
    chat.step("t4", "Edit", edit, "The file has been updated.");
    let page = json!({"url": "https://docs.rs/tokio", "prompt": "How is a file synced?"});
    chat.step("t5", "WebFetch", page, "File::sync_all waits for the disk.");
    chat.write(screens, "chat.turns-live-run");
    chat.feed(FeedAct::Run("t3".to_owned()));
    chat.feed(FeedAct::Detail("t3".to_owned()));
    chat.feed(FeedAct::Detail("t4".to_owned()));
    chat.write(screens, "chat.turns-run-opened");
}

fn markdown(screens: &Screens) {
    let mut chat = ChatPocket::open("relay-flake");
    chat.say("Show me every form of markdown.");
    for (_, source) in ui_format::GALLERY {
        chat.agent_does(&[said(source)]);
    }
    chat.write(screens, "chat.markdown");
}

/// Pictures, a file and a long paste among the words of a message sent and
/// of one being written.
fn attachments(screens: &Screens) {
    const RUNBOOK: &[u8] = b"%PDF-1.7\n% How to roll a deploy back.\n";
    let mut chat = ChatPocket::open("relay-flake");
    let log = "relay::link  hello sent, waiting for the acknowledgement\n".repeat(34);
    let mut source = 0;
    let mut writes = |chat: &mut ChatPocket| {
        let mut file = |chat: &mut ChatPocket, name: &str, mime: &str, bytes: &[u8]| {
            source += 1;
            chat.pick_of(source, name, mime, bytes.len() as u64);
            chat.file_is(source, bytes);
        };
        chat.type_words("The dashboard looks like ");
        file(chat, "dashboard-before.png", "image/png", PICTURE);
        chat.type_words(" since the deploy. The steps to roll back are in ");
        file(chat, "relay-runbook.pdf", "application/pdf", RUNBOOK);
        chat.type_words(", and this is what the relay logged: ");
        chat.act(ComposerAct::Write(MessageAct::AttachText {
            text: log.clone(),
            at: None,
            over: 0,
        }));
    };
    writes(&mut chat);
    chat.act(ComposerAct::Send);
    chat.p.w.advance(9_000);
    chat.agent_does(&[said("I’ll read the runbook before I touch the deploy.")]);
    writes(&mut chat);
    let rows = chat.p.app.screen().chats[&chat.chat].rows.iter();
    let prompts = rows.filter_map(|row| match &row.kind {
        RowKind::Prompt { text, .. } => Some(text),
        _ => None,
    });
    let pictures = prompts.flatten().filter_map(|part| match part {
        ProsePart::Attachment(AttachmentView::Image(blob)) => Some(ByteKey(blob.hash.clone())),
        _ => None,
    });
    let pictures: Vec<_> = pictures.collect();
    assert!(!pictures.is_empty(), "the message holds a picture");
    for picture in pictures {
        chat.feed(FeedAct::Fetch(picture));
    }
    chat.write(screens, "chat.attachments");
}

fn asks(screens: &Screens) {
    let edit = wire::EditInput {
        replacements: vec![wire::Replacement {
            old: "    sleep(Duration::from_millis(50)).await;".to_owned(),
            new: "    // The hello takes longer than any sleep on a slow runner.\n    link.settled().await;".to_owned(),
        }],
        ..Default::default()
    };
    let edit = wire::ClaudePermissionAsk {
        tool_name: "Edit".to_owned(),
        input: Some(wire::ClaudeToolInput {
            subject: "tests/reconnect.rs".to_owned(),
            of: Some(wire::claude_tool_input::Of::Edit(edit)),
        }),
        scopes: vec![wire::ClaudeGrant {
            mode: Some("acceptEdits".to_owned()),
            destination: wire::ScopeDestination::Session as i32,
            destination_word: "session".to_owned(),
            ..Default::default()
        }],
        ..Default::default()
    };
    ChatPocket::asked(claude_ask::Body::Permission(edit)).write(screens, "ask.edit");

    let link = wire::LinkAsk {
        server: "linear".to_owned(),
        message: "Sign in to Linear to read the issue this test is about.".to_owned(),
        url: "https://linear.app/oauth/authorize?client_id=1234567890&redirect_uri=http%3A%2F%2Flocalhost%3A1234%2Fcallback&scope=read,write".to_owned(),
    };
    ChatPocket::asked(claude_ask::Body::Link(link)).write(screens, "ask.link");

    let form = wire::FormAsk {
        server: "tracker".to_owned(),
        message: "File an issue for the flaky test?".to_owned(),
        schema_json: json!({
            "type": "object",
            "required": ["title"],
            "properties": {
                "title": {"type": "string", "title": "Title", "minLength": 3},
                "copies": {"type": "integer", "title": "Runs that failed", "default": 2, "maximum": 5},
                "assign": {"type": "boolean", "title": "Assign it to me", "default": true},
                "size": {"title": "Size", "enum": ["Small", "Large"]},
            },
        })
        .to_string()
        .into_bytes(),
    };
    ChatPocket::asked(claude_ask::Body::Form(form)).write(screens, "ask.form");

    let option = |label: &str, description: &str, preview: &str| wire::QuestionOption {
        label: label.to_owned(),
        description: description.to_owned(),
        preview: preview.to_owned(),
        ..Default::default()
    };
    let questions = vec![
        wire::Question {
            header: "Wait".to_owned(),
            question: "How should the test wait for the link?".to_owned(),
            options: vec![
                option(
                    "On an event",
                    "`link.settled()`",
                    "link.settled().await;\nrelay.cut(&link);",
                ),
                option(
                    "For longer",
                    "Sleeps 200 ms",
                    "sleep(Duration::from_millis(200)).await;",
                ),
            ],
            allow_other: true,
            ..Default::default()
        },
        wire::Question {
            header: "Platforms".to_owned(),
            question: "Where should it run?".to_owned(),
            options: vec![
                option("macOS", "", ""),
                option("Linux", "", ""),
                option("Windows", "", ""),
            ],
            multi_select: true,
            ..Default::default()
        },
    ];
    let question = claude_ask::Body::Question(wire::QuestionAsk { questions });
    let mut chat = ChatPocket::asked(question);
    chat.write(screens, "ask.questions");

    let mut chat = ChatPocket::open("relay-flake");
    chat.say("Fix the flaky relay test.");
    chat.studio.agent_asks_the_unknown(&chat.agent, "ask");
    chat.p.w.settle();
    chat.write(screens, "ask.unknown");
}

/// One white pixel.
const PICTURE: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 0x3a, 0x7e, 0x9b, 0x55, 0, 0, 0, 0x0a, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9c, 0x63, 0xf8, 0x0f, 0, 1, 1, 1, 0, 0xb1, 0x38, 0xf6, 0x14, 0, 0, 0, 0, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];
