//! A chat's rows of every kind, and everything an agent can ask.

use app_core::composer::ComposerAct;
use app_core::feed::FeedAct;
use app_core::message::MessageAct;
use app_core::{Act, RowKind};
use serde_json::json;
use ui_format::{AttachmentView, ProsePart};
use wire::{
    ByteKey, ClaudeToolCall, ClaudeToolInput, ToolClass, ToolState, claude_ask, claude_tool_input,
};

use crate::pocket::{ChatPocket, Scene, Screens, said};

pub const SCENES: &[Scene] = &[steps, markdown, attachments, asks];

impl ChatPocket {
    /// The agent called a tool, which came to this.
    fn called(&mut self, id: &str, call: ClaudeToolCall) {
        self.p.w.advance(1_200);
        self.studio.agent_called(&self.agent, id, &call);
        self.p.w.settle();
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

/// A call that went well, about `subject`.
fn call(name: &str, class: ToolClass, subject: &str) -> ClaudeToolCall {
    ClaudeToolCall {
        name: name.to_owned(),
        class: class as i32,
        state: ToolState::Succeeded as i32,
        input: Some(ClaudeToolInput {
            subject: subject.to_owned(),
            of: None,
        }),
        ..Default::default()
    }
}

fn shell(command: &str, description: &str) -> ClaudeToolCall {
    let mut call = call("Bash", ToolClass::Consequential, command);
    let description = description.to_owned();
    let shell = claude_tool_input::Of::Shell(wire::ShellInput { description });
    call.input.as_mut().expect("it has one").of = Some(shell);
    call
}

/// A turn that did a bit of everything, its steps folded and then opened.
fn steps(screens: &Screens) {
    let writer = "crates/journal/src/writer.rs";
    let mut chat = ChatPocket::open("journal-tests");
    chat.say("Make the journal’s tests pass.");
    chat.agent_does(&[said("I’ll look at what the writer does first.")]);
    chat.called("t1", call("Read", ToolClass::Read, writer));
    chat.called("t2", call("Grep", ToolClass::Search, "ROTATE_AT"));
    let page = call("WebFetch", ToolClass::Fetch, "https://docs.rs/tokio");
    chat.called("t3", page);
    let lines = (1..=48).map(|n| format!("test writer::case_{n:02} ... ok\n"));
    let failed = "test writer::rotates ... FAILED\n\ntest result: FAILED. 48 passed; 1 failed\n";
    let tests = ClaudeToolCall {
        state: ToolState::Failed as i32,
        outcome_text: lines.chain([failed.to_owned()]).collect(),
        ..shell("cargo test -p journal", "Run the journal’s tests")
    };
    chat.called("t4", tests);
    chat.agent_does(&[said("The writer rotates one byte too late.")]);
    let old = "        if self.len > ROTATE_AT {";
    let new = "        if self.len >= ROTATE_AT {\n            self.sync()?;";
    let edit = claude_tool_input::Of::Edit(wire::EditInput {
        replacements: vec![wire::Replacement {
            old: old.to_owned(),
            new: new.to_owned(),
        }],
        ..Default::default()
    });
    let hunk = [
        "     fn wrote(&mut self) -> Result<()> {",
        "-        if self.len > ROTATE_AT {",
        "+        if self.len >= ROTATE_AT {",
        "+            self.sync()?;",
        "             self.rotate()?;",
        "         }",
    ];
    let mut wrote = ClaudeToolCall {
        line: Some(61),
        patch: vec![wire::PatchHunk {
            old_start: 60,
            new_start: 60,
            lines: hunk.map(str::to_owned).to_vec(),
        }],
        ..call("Edit", ToolClass::Consequential, writer)
    };
    wrote.input.as_mut().expect("it has one").of = Some(edit);
    chat.called("t5", wrote);
    let push = ClaudeToolCall {
        state: ToolState::Denied as i32,
        decision: Some(wire::ToolDecision {
            outcome: wire::DecisionOutcome::Denied as i32,
            note: "Not before the tests pass.".to_owned(),
            granted: None,
        }),
        ..shell("git push", "Push the branch")
    };
    chat.called("t6", push);
    chat.write(screens, "chat.turns-live-run");
    for member in ["t4", "t6"] {
        chat.feed(FeedAct::Run(member.to_owned()));
    }
    chat.write(screens, "chat.turns-run-opened");
    chat.feed(FeedAct::Detail("t4".to_owned()));
    chat.write(screens, "chat.turns-step-opened");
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
        replacements: vec![
            wire::Replacement {
                old: "    sleep(Duration::from_millis(50)).await;".to_owned(),
                new: "    // The hello takes longer than any sleep on a slow runner.\n    link.settled().await;".to_owned(),
            },
            // More than shows at first.
            wire::Replacement {
                old: String::new(),
                new: (1..=14).map(|at| format!("    link.cut({at}).await;\n")).collect(),
            },
        ],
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

    let mut chat = ChatPocket::open_of("codex", "relay-flake");
    chat.say("Fix the flaky relay test.");
    let access = wire::AccessGrant {
        reason: "The test’s crates come from the registry, and what is built goes beside the \
                 repository."
            .to_owned(),
        read: vec!["/Users/ada/.cargo/registry".to_owned()],
        write: vec!["/Users/ada/src/amux-target".to_owned()],
        network: true,
        network_hosts: vec!["index.crates.io".to_owned(), "static.crates.io".to_owned()],
    };
    let access = wire::codex_ask::Body::Access(access);
    chat.studio.codex_asks(&chat.agent, "ask", access);
    chat.p.w.settle();
    chat.write(screens, "ask.access");
}

/// One white pixel.
const PICTURE: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 0x3a, 0x7e, 0x9b, 0x55, 0, 0, 0, 0x0a, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9c, 0x63, 0xf8, 0x0f, 0, 1, 1, 1, 0, 0xb1, 0x38, 0xf6, 0x14, 0, 0, 0, 0, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];
