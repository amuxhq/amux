//! What each kind's state says to a person's lock screen.
//!
//! A notice is a projection of an interpreter's state, built with every
//! snapshot so it cannot drift from the body beside it. The daemon holds and
//! sends it without decoding anything, so this is where a provider's asks
//! and failures become the few shapes a notification has.

use wire::{
    AccessWant, AskNotice, BlockedNotice, ChangeWant, Empty, Notice, OtherWant, PlanWant,
    QuestionWant, RunWant, UsageBlock, UseWant, acp_ask, ask_notice, blocked_notice, claude_ask,
    claude_tool_input, codex_ask, notice,
};

/// The most bytes any one string keeps. A push has a few kilobytes for the
/// whole notice, sealed and encoded, and a lock screen shows a few lines.
const MOST_BYTES: usize = 600;

fn clip(text: &str) -> String {
    let text = text.trim();
    if text.len() <= MOST_BYTES {
        return text.to_owned();
    }
    format!("{}…", &text[..text.floor_char_boundary(MOST_BYTES)])
}

/// What an agent wrote for a person, its markdown read rather than shown, as
/// every line quoted from a reply is. A command, a path or a tool's name is
/// quoted as it is: a mark dropped from one would say another thing.
fn prose(text: &str) -> String {
    clip(&preview::plain_words(text))
}

fn wants_ask(key: &str, wants: ask_notice::Wants, why: &str, more: u32) -> Notice {
    Notice {
        of: Some(notice::Of::Ask(AskNotice {
            key: key.to_owned(),
            wants: Some(wants),
            why: prose(why),
            more,
        })),
    }
}

fn run(command: &str) -> ask_notice::Wants {
    ask_notice::Wants::Run(RunWant {
        command: clip(command),
    })
}

fn use_tool(server: &str, tool: &str) -> ask_notice::Wants {
    ask_notice::Wants::Use(UseWant {
        server: clip(server),
        tool: clip(tool),
    })
}

fn question(asked: &wire::QuestionAsk) -> ask_notice::Wants {
    let first = asked.questions.first();
    ask_notice::Wants::Question(QuestionWant {
        text: prose(first.map_or("", |question| {
            if question.question.is_empty() {
                &question.header
            } else {
                &question.question
            }
        })),
    })
}

fn plan(title: &str) -> ask_notice::Wants {
    ask_notice::Wants::Plan(PlanWant {
        title: prose(title),
    })
}

fn other(text: &str) -> ask_notice::Wants {
    ask_notice::Wants::Other(OtherWant {
        text: clip(text),
        server: String::new(),
    })
}

fn from_server(server: &str, text: &str) -> ask_notice::Wants {
    ask_notice::Wants::Other(OtherWant {
        text: prose(text),
        server: clip(server),
    })
}

fn access(reason: &str) -> ask_notice::Wants {
    ask_notice::Wants::Access(AccessWant {
        reason: prose(reason),
    })
}

/// The title a plan's first line gives it, when it gives one of its own.
pub(crate) fn plan_title(text: &str) -> String {
    let first = text.trim_start().lines().next().unwrap_or_default();
    let title = first
        .strip_prefix('#')
        .map_or("", |heading| heading.trim_start_matches('#').trim());
    if title.eq_ignore_ascii_case("plan") {
        return String::new();
    }
    // A notification already says it is a plan.
    title
        .strip_prefix("Plan:")
        .unwrap_or(title)
        .trim()
        .to_owned()
}

/// Claude's head ask, either kind of Claude. A permission says what it would
/// run or change where the input is that; any other tool says only its name,
/// because its arguments are the tool's own and could be anything.
pub(crate) fn claude_ask(asked: &wire::ClaudeAsk, more: u32, plan_title: &str) -> Notice {
    let (wants, why) = match &asked.body {
        Some(claude_ask::Body::Permission(permission)) => {
            let input = permission.input.as_ref();
            let subject = input.map_or("", |input| input.subject.as_str());
            match input.and_then(|input| input.of.as_ref()) {
                Some(claude_tool_input::Of::Shell(shell)) => (
                    run(subject),
                    first_said(&[
                        &permission.reason,
                        &permission.description,
                        &shell.description,
                    ]),
                ),
                Some(claude_tool_input::Of::Edit(edit)) => (
                    ask_notice::Wants::Change(ChangeWant {
                        path: clip(subject),
                        files: 1,
                        // A write may make the file or replace it.
                        created: (!edit.write).then_some(false),
                    }),
                    permission.reason.as_str(),
                ),
                _ => (
                    use_tool(&permission.server, &permission.tool_name),
                    permission.reason.as_str(),
                ),
            }
        }
        Some(claude_ask::Body::Question(asked)) => (question(asked), ""),
        Some(claude_ask::Body::Plan(_)) => (plan(plan_title), ""),
        Some(claude_ask::Body::Form(form)) => (from_server(&form.server, &form.message), ""),
        Some(claude_ask::Body::Link(link)) => (from_server(&link.server, &link.message), ""),
        None => (other(""), ""),
    };
    wants_ask(&asked.key, wants, why, more)
}

pub(crate) fn codex_ask(asked: &wire::CodexAsk, more: u32, plan_title: &str) -> Notice {
    let (wants, why) = match &asked.body {
        Some(codex_ask::Body::Command(command)) => (run(&command.command), command.reason.as_str()),
        Some(codex_ask::Body::FileChange(change)) => (
            ask_notice::Wants::Change(ChangeWant {
                path: clip(change.changes.first().map_or("", |file| file.path.as_str())),
                files: change.changes.len() as u32,
                created: Some(
                    change.changes.len() == 1
                        && change.changes[0].kind() == wire::FileChangeKind::Add,
                ),
            }),
            change.reason.as_str(),
        ),
        Some(codex_ask::Body::McpTool(tool)) => (use_tool(&tool.server, &tool.tool), ""),
        Some(codex_ask::Body::McpForm(form)) => (from_server(&form.server, &form.message), ""),
        Some(codex_ask::Body::McpLink(link)) => (from_server(&link.server, &link.message), ""),
        Some(codex_ask::Body::Access(asked)) => (access(&asked.reason), ""),
        Some(codex_ask::Body::Question(asked)) => (question(asked), ""),
        Some(codex_ask::Body::Plan(_)) => (plan(plan_title), ""),
        None => (other(""), ""),
    };
    wants_ask(&asked.key, wants, why, more)
}

/// An ACP agent's head ask. A permission names its call only in the agent's
/// own words (its title), never a command or a path amux could read apart,
/// so the notice quotes the title.
pub(crate) fn acp_ask(asked: &wire::AcpAsk, more: u32, _plan_title: &str) -> Notice {
    let wants = match &asked.body {
        Some(acp_ask::Body::Permission(permission)) => other(&permission.title),
        Some(acp_ask::Body::Form(form)) => from_server(&form.server, &form.message),
        Some(acp_ask::Body::Link(link)) => from_server(&link.server, &link.message),
        Some(acp_ask::Body::Question(asked)) => question(asked),
        None => other(""),
    };
    wants_ask(&asked.key, wants, "", more)
}

fn first_said<'a>(texts: &[&'a str]) -> &'a str {
    texts
        .iter()
        .copied()
        .find(|text| !text.is_empty())
        .unwrap_or_default()
}

pub(crate) fn signed_out() -> BlockedNotice {
    BlockedNotice {
        why: Some(blocked_notice::Why::SignedOut(Empty {})),
    }
}

/// The model answered, so the sign-in works. A provider that recovers by
/// itself reports no change of sign-in, and a card stating otherwise takes
/// the place of the composer.
pub(crate) fn model_answered(sign_in: &mut Option<wire::SignIn>) {
    if let Some(sign_in) = sign_in
        .as_mut()
        .filter(|sign_in| sign_in.state != wire::SignInState::SignedIn as i32)
    {
        sign_in.state = wire::SignInState::SignedIn as i32;
        sign_in.message.clear();
    }
}

pub(crate) fn usage_spent(resets_at_ms: Option<i64>) -> BlockedNotice {
    BlockedNotice {
        why: Some(blocked_notice::Why::Usage(UsageBlock { resets_at_ms })),
    }
}

pub(crate) fn failed(message: &str) -> BlockedNotice {
    BlockedNotice {
        why: Some(blocked_notice::Why::Failed(wire::BlockedFailed {
            message: clip(message),
        })),
    }
}

/// A notice on one line, for the goldens.
#[cfg(any(test, feature = "golden"))]
pub(crate) fn describe(notice: &Notice) -> String {
    let wants = |wants: &Option<ask_notice::Wants>| match wants {
        Some(ask_notice::Wants::Run(run)) => format!("run {:?}", run.command),
        Some(ask_notice::Wants::Change(change)) => {
            format!(
                "change {:?} files={} created={:?}",
                change.path, change.files, change.created
            )
        }
        Some(ask_notice::Wants::Use(tool)) => format!("use {:?} {:?}", tool.server, tool.tool),
        Some(ask_notice::Wants::Question(question)) => format!("question {:?}", question.text),
        Some(ask_notice::Wants::Plan(plan)) => format!("plan {:?}", plan.title),
        Some(ask_notice::Wants::Access(access)) => format!("access {:?}", access.reason),
        Some(ask_notice::Wants::Other(other)) => {
            format!("other {:?} {:?}", other.server, other.text)
        }
        None => "nothing".to_owned(),
    };
    match &notice.of {
        Some(notice::Of::Ask(ask)) => format!(
            "ask {} {} why={:?} more={}",
            ask.key,
            wants(&ask.wants),
            ask.why,
            ask.more
        ),
        Some(notice::Of::Blocked(blocked)) => match &blocked.why {
            Some(blocked_notice::Why::SignedOut(_)) => "blocked signed-out".to_owned(),
            Some(blocked_notice::Why::Usage(usage)) => {
                format!("blocked usage resets={:?}", usage.resets_at_ms)
            }
            Some(blocked_notice::Why::Failed(failed)) => {
                format!("blocked failed {:?}", failed.message)
            }
            None => "blocked".to_owned(),
        },
        Some(notice::Of::Died(died)) => {
            let ended = died.ended.clone().unwrap_or_default();
            format!("died {} {:?}", ended.cause, ended.detail)
        }
        None => "nothing".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_string_is_clipped_on_a_character_boundary() {
        let clipped = clip(&format!("a{}", "é".repeat(MOST_BYTES)));
        assert!(clipped.len() <= MOST_BYTES + '…'.len_utf8());
        assert!(clipped.ends_with('…'));
        assert_eq!(clip("  short  "), "short");
    }

    #[test]
    fn what_an_agent_wrote_is_quoted_without_its_markdown_and_a_command_as_it_is() {
        let asked = |text: &str| {
            let question = wire::Question {
                question: text.to_owned(),
                ..Default::default()
            };
            question_of(wire::QuestionAsk {
                questions: vec![question],
            })
        };
        assert_eq!(
            asked("Which **harbours** should `tides` know?\n\n- [Whitby](x)\n- `Vec<T>` or <b>?"),
            "Which harbours should tides know? Whitby Vec<T> or <b>?"
        );
        let command = "echo **a** `b` _c_";
        assert_eq!(
            run(command),
            ask_notice::Wants::Run(RunWant {
                command: command.to_owned()
            })
        );
    }

    fn question_of(asked: wire::QuestionAsk) -> String {
        match question(&asked) {
            ask_notice::Wants::Question(question) => question.text,
            other => panic!("a question: {other:?}"),
        }
    }

    #[test]
    fn a_plan_is_titled_by_a_heading_of_its_own() {
        assert_eq!(
            plan_title("# Update the README\n\n- step"),
            "Update the README"
        );
        assert_eq!(plan_title("# Plan: Update it\n- step"), "Update it");
        assert_eq!(plan_title("\n## Plan\n- step"), "");
        assert_eq!(plan_title("- step\n- step"), "");
    }
}
