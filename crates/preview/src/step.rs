//! A step an agent took, named in one line: what the agent said a command
//! is for, else the command, the file, the query or the tool.

use wire::claude_tool_input::Of as Input;
use wire::work::Of as Work;
use wire::{AcpToolKind, AmuxSubagentAction, StepLine};

/// `path` relative to the agent's `folder` when the file is inside it,
/// else whole. A file the agent works on is nearly always in its own
/// folder, and the absolute path repeats that folder at the front, where a
/// narrow screen has to cut it to show the file's name. Paths are the
/// host's, so either separator ends the folder.
pub fn within(folder: &str, path: &str) -> String {
    let folder = folder.trim_end_matches(['/', '\\']);
    if folder.is_empty() {
        return path.to_owned();
    }
    match path.strip_prefix(folder) {
        Some(rest) if rest.starts_with(['/', '\\']) && rest.len() > 1 => rest[1..].to_owned(),
        _ => path.to_owned(),
    }
}

/// What a call of Claude's names: its command, file or query.
pub fn claude_subject(tool: &wire::ClaudeToolCall) -> &str {
    tool.input
        .as_ref()
        .map_or("", |input| input.subject.as_str())
}

/// What a web search of Codex's looks for or opens.
pub fn web_subject(search: &wire::WebSearch) -> &str {
    let first = |a, b| if str::is_empty(a) { b } else { a };
    match search.action() {
        wire::WebAction::OpenPage => first(&search.url, &search.query),
        wire::WebAction::FindInPage => first(&search.pattern, &search.url),
        wire::WebAction::Search | wire::WebAction::Unspecified => first(&search.query, &search.url),
    }
}

/// The command a call runs and what the agent said it is for; a call
/// whose agent named no command is titled by what the agent called it.
pub fn acp_command(tool: &wire::AcpTool) -> (&str, &str) {
    if tool.command.is_empty() {
        (&tool.title, "")
    } else {
        (&tool.command, &tool.command_description)
    }
}

/// What an ACP agent's call acts on: the command it runs or the file it
/// names, else its title.
pub fn acp_subject(tool: &wire::AcpTool) -> &str {
    match tool.kind() {
        AcpToolKind::Execute => acp_command(tool).0,
        _ => tool
            .locations
            .first()
            .map_or(&tool.title, |location| &location.path),
    }
}

/// A call of Claude's as a step; None for one no client draws and for its
/// subagents, which are its own business.
pub fn claude_step(folder: &str, tool: &wire::ClaudeToolCall) -> Option<StepLine> {
    if tool.server == wire::AMUX_TOOL_SERVER && amux_own(&tool.name, tool.amux_subagent.as_ref())
        || !tool.child_agent_id.is_empty()
    {
        return None;
    }
    let description = match tool.input.as_ref().and_then(|input| input.of.as_ref()) {
        Some(Input::TaskList(_) | Input::Subagent(_)) => return None,
        Some(Input::Shell(shell)) => shell.description.as_str(),
        _ => "",
    };
    let name = if ended(tool.state) { &tool.name } else { "" };
    named(folder, description, [claude_subject(tool), name])
}

/// Codex's work as a step; None for its child threads and for what says
/// nothing.
pub fn codex_step(folder: &str, work: &wire::Work) -> Option<StepLine> {
    let subject = match work.of.as_ref()? {
        Work::Command(command) => [command.command.as_str(), ""],
        Work::WebSearch(search) => [web_subject(search), ""],
        Work::FileChange(change) => [change.changes.first()?.path.as_str(), ""],
        Work::Mcp(call)
            if call.server == wire::AMUX_TOOL_SERVER
                && amux_own(&call.tool, call.amux_subagent.as_ref()) =>
        {
            return None;
        }
        Work::Mcp(call) if ended(work.state) => [call.subject.as_str(), &call.tool],
        Work::Mcp(call) => [call.subject.as_str(), ""],
        Work::Image(image) => [image.path.as_str(), ""],
        Work::Collab(_) => return None,
    };
    named(folder, "", subject)
}

/// An ACP agent's call as a step; None for a question tool's, which its
/// ask stands for, and for amux's own.
pub fn acp_step(folder: &str, tool: &wire::AcpTool) -> Option<StepLine> {
    if !tool.ask_item_key.is_empty()
        || !tool.amux_tool.is_empty() && amux_own(&tool.amux_tool, tool.amux_subagent.as_ref())
    {
        return None;
    }
    let (subject, description) = match tool.kind() {
        AcpToolKind::Execute => acp_command(tool),
        _ => (acp_subject(tool), ""),
    };
    // The title of a call just begun is often only its tool's name.
    let begun = tool.state == wire::ToolState::Pending as i32
        || tool.kind() == AcpToolKind::Unspecified && !ended(tool.state);
    let subject = if begun && subject == tool.title {
        ""
    } else {
        subject
    };
    named(folder, description, [subject, ""])
}

/// Whether a call has ended. Until then one named by nothing but its tool
/// may still be waiting for its input, and the row would say the tool for a
/// moment and then the file.
fn ended(state: i32) -> bool {
    use wire::ToolState::{Pending, Running, Unspecified};
    ![Unspecified, Pending, Running].contains(&wire::ToolState::try_from(state).unwrap_or_default())
}

/// Whether a call of amux's own tools is no step to name: one that looks
/// around the fleet, which no client draws, one that says what the agent is
/// working on, which is for other agents, and one that starts or stops
/// another agent.
fn amux_own(tool: &str, subagent: Option<&wire::AmuxSubagentCall>) -> bool {
    matches!(
        tool,
        wire::AGENTS_TOOL | wire::HOSTS_TOOL | wire::WORKING_ON_TOOL
    ) || subagent.is_some_and(|call| call.action() != AmuxSubagentAction::Unspecified)
}

fn named(folder: &str, description: &str, subjects: [&str; 2]) -> Option<StepLine> {
    if let Some(words) = first_line(description) {
        return Some(StepLine { words, code: false });
    }
    let words = subjects
        .iter()
        .find_map(|subject| first_line(&within(folder, subject.trim())))?;
    Some(StepLine { words, code: true })
}

fn first_line(text: &str) -> Option<String> {
    let line = super::without_direction_controls(text.trim().lines().next()?);
    let line = line.trim_end();
    (!line.is_empty()).then(|| super::clipped(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude(name: &str, subject: &str, of: Option<Input>) -> wire::ClaudeToolCall {
        wire::ClaudeToolCall {
            name: name.into(),
            input: Some(wire::ClaudeToolInput {
                subject: subject.into(),
                of,
            }),
            ..Default::default()
        }
    }

    fn said(step: Option<StepLine>) -> Option<(String, bool)> {
        step.map(|step| (step.words, step.code))
    }

    #[test]
    fn a_step_is_named_by_its_purpose_then_its_subject_then_its_tool() {
        let shell = |description: &str| {
            Some(Input::Shell(wire::ShellInput {
                description: description.into(),
            }))
        };
        let of = |name, subject, input| said(claude_step("/w", &claude(name, subject, input)));
        assert_eq!(
            of("Bash", "cargo test", shell("Run the tests")),
            Some(("Run the tests".into(), false))
        );
        assert_eq!(
            of("Bash", "cargo test\n--all", shell("")),
            Some(("cargo test".into(), true))
        );
        assert_eq!(
            of("Read", "/w/src/lib.rs", None),
            Some(("src/lib.rs".into(), true))
        );
        let mut bare = claude("get_issue", "", None);
        bare.state = wire::ToolState::Running as i32;
        assert_eq!(claude_step("/w", &bare), None, "its input may still come");
        bare.state = wire::ToolState::Succeeded as i32;
        assert_eq!(
            said(claude_step("/w", &bare)),
            Some(("get_issue".into(), true))
        );
    }

    #[test]
    fn codex_names_the_file_it_changes() {
        let work = wire::Work {
            of: Some(Work::FileChange(wire::FileChangeWork {
                changes: vec![wire::FileChange {
                    path: "/w/a.rs".into(),
                    ..Default::default()
                }],
            })),
            ..Default::default()
        };
        assert_eq!(said(codex_step("/w", &work)), Some(("a.rs".into(), true)));
    }

    #[test]
    fn subagents_and_calls_no_client_draws_are_no_step() {
        let mut call = claude("Agent", "Review", Some(Input::Subagent(Default::default())));
        assert_eq!(claude_step("/w", &call), None);
        call = claude("list_agents", "", None);
        call.server = wire::AMUX_TOOL_SERVER.into();
        call.name = wire::AGENTS_TOOL.into();
        assert_eq!(claude_step("/w", &call), None);
        let asks = wire::AcpTool {
            title: "Ask".into(),
            ask_item_key: "ask:1".into(),
            ..Default::default()
        };
        assert_eq!(acp_step("/w", &asks), None);
    }
}
