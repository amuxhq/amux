//! What the agent asks, and the answers there are to it.

use app_core::{AskBody, AskCard, ChoiceOutcome, FieldProblem};

use crate::said::{count_of, plural, scope};

pub const UNKNOWN: &str = "The agent is asking something this version of amux can’t read. \
                           Stop the turn to move on.";
pub const NOT_CONFIRMED: &str = "Your answer may not have arrived";
pub const NOT_ACCEPTED: &str = "Your answer wasn’t accepted";

pub fn headline(body: &AskBody) -> String {
    let said = match body {
        AskBody::Command { .. } => "Wants to run a command",
        AskBody::Edit { files, .. } if *files > 1 => return format!("Wants to edit {files} files"),
        AskBody::Edit {
            created: Some(true),
            ..
        } => "Wants to create a file",
        // It may be there already: the agent says which once it is done.
        AskBody::Edit { created: None, .. } => "Wants to write a file",
        AskBody::Edit { .. } => "Wants to edit a file",
        AskBody::Tool { server, tool, .. } if server.is_empty() => {
            return format!("Wants to use {tool}");
        }
        AskBody::Tool { server, tool, .. } => return format!("Wants to use {server} · {tool}"),
        AskBody::Question(all) if all.len() == 1 => "Question",
        AskBody::Question(all) => return plural(all.len(), "question", "questions"),
        AskBody::Plan { .. } => "Plan ready",
        AskBody::Form { server, .. } => return format!("{server} needs details"),
        AskBody::Link { server, .. } => return format!("{server} wants you to open a link"),
        AskBody::Access { .. } => "Wants more access",
        AskBody::SetUp {
            repository,
            changes,
            ..
        } => {
            return match changes {
                true => format!("Wants to change {repository}’s setup"),
                false => format!("Wants to set up sandboxes for {repository}"),
            };
        }
        AskBody::Key { title, .. } => return title.clone(),
        AskBody::Unknown => "Can’t answer this here",
    };
    said.to_owned()
}

/// Which of those that wait this is.
pub fn position(card: &AskCard) -> Option<String> {
    (card.count > 1).then(|| format!("{} of {}", card.position, card.count))
}

/// An answer by what comes of it, for a button.
pub fn answer(outcome: &ChoiceOutcome) -> String {
    let named = |value: &str, name: &str| match name {
        "" => value.to_owned(),
        name => name.to_owned(),
    };
    let said = match outcome {
        ChoiceOutcome::AllowOnce => "Allow",
        ChoiceOutcome::AllowAlways {
            subjects,
            directories,
            mode,
            mode_name,
            scope: reach,
        } => {
            let reach = scope(reach);
            return match (subjects.join(", "), directories.join(", ")) {
                (none, nowhere) if none.is_empty() && nowhere.is_empty() => match &**mode {
                    "" => format!("Always allow {reach}"),
                    mode => format!("Switch to {}", named(mode, mode_name)),
                },
                (none, folders) if none.is_empty() => format!("Allow access to {folders} {reach}"),
                (what, _) => format!("Always allow {what} {reach}"),
            };
        }
        ChoiceOutcome::AllowForSession => "Allow for this session",
        ChoiceOutcome::AllowSimilar { prefix } => {
            return format!("Allow commands starting with {}", prefix.join(" "));
        }
        ChoiceOutcome::AllowNetwork { hosts } if hosts.is_empty() => "Allow network access",
        ChoiceOutcome::AllowNetwork { hosts } => {
            return format!("Allow network access to {}", hosts.join(", "));
        }
        ChoiceOutcome::Deny => "Deny",
        ChoiceOutcome::DenyAndStop => "Deny and stop",
        ChoiceOutcome::ApprovePlan { mode, .. } if mode.is_empty() => "Approve",
        ChoiceOutcome::ApprovePlan { mode, mode_name } => {
            return format!("Approve and switch to {}", named(mode, mode_name));
        }
        ChoiceOutcome::SendBack => "Send back",
        // The agent's own words, for what it decides itself.
        ChoiceOutcome::Offered { name, .. } => name,
        ChoiceOutcome::Submit => "Submit",
        ChoiceOutcome::Decline => "Decline",
        ChoiceOutcome::OpenLink => "I’m done",
        ChoiceOutcome::GrantForTurn => "Grant for this turn",
        ChoiceOutcome::GrantForSession => "Grant for this session",
        ChoiceOutcome::UseSetUp { changes: false } => "Use This Setup",
        ChoiceOutcome::UseSetUp { changes: true } => "Update",
        ChoiceOutcome::UseSetUpAndOpenPullRequest { changes: false } => {
            "Use and Open a Pull Request"
        }
        ChoiceOutcome::UseSetUpAndOpenPullRequest { changes: true } => {
            "Update and Open a Pull Request"
        }
        ChoiceOutcome::DontUseSetUp { changes: false } => "Don’t Use",
        ChoiceOutcome::DontUseSetUp { changes: true } => "Don’t Update",
        ChoiceOutcome::AllowKey { label } => label,
        ChoiceOutcome::AllowKeyToRead => "Allow Only Reading",
        ChoiceOutcome::SendWithKey => "Send",
        ChoiceOutcome::RunWithKey => "Run",
        ChoiceOutcome::NotNow => "Not Now",
    };
    said.to_owned()
}

/// What an approval does besides, to be turned on or off.
pub fn besides(outcome: &ChoiceOutcome) -> String {
    match outcome {
        ChoiceOutcome::ApprovePlan { mode, mode_name } => {
            let name = if mode_name.is_empty() {
                mode
            } else {
                mode_name
            };
            format!("Switch to {name}")
        }
        ChoiceOutcome::GrantForSession => "For this session".to_owned(),
        other => answer(other),
    }
}

/// What is wrong with what a form's field holds.
pub fn problem(problem: &FieldProblem) -> String {
    let letters = |count: u32| count_of(count, "character");
    match problem {
        FieldProblem::Required => "Required".to_owned(),
        FieldProblem::NotANumber => "Enter a number".to_owned(),
        FieldProblem::NotWholeNumber => "Enter a whole number".to_owned(),
        FieldProblem::BelowMinimum { minimum } => format!("At least {minimum}"),
        FieldProblem::AboveMaximum { maximum } => format!("At most {maximum}"),
        FieldProblem::TooShort { min_length } => format!("At least {}", letters(*min_length)),
        FieldProblem::TooLong { max_length } => format!("At most {}", letters(*max_length)),
        FieldProblem::TooFew { min_items } => format!("Pick at least {min_items}"),
        FieldProblem::TooMany { max_items } => format!("Pick at most {max_items}"),
    }
}

#[cfg(test)]
mod tests {
    use app_core::Scope;

    use super::*;

    #[test]
    fn what_is_asked_is_said_in_a_line() {
        let edit = |files, created| AskBody::Edit {
            path: "src/lib.rs".to_owned(),
            files,
            added: 1,
            removed: 0,
            patch: Vec::new(),
            line: None,
            reason: String::new(),
            created,
        };
        let tool = |server: &str| AskBody::Tool {
            server: server.to_owned(),
            tool: "forecast".to_owned(),
            arguments: String::new(),
        };
        let link = AskBody::Link {
            server: "linear".to_owned(),
            message: String::new(),
            url: String::new(),
            local_page: false,
        };
        let said = [
            (edit(1, Some(true)), "Wants to create a file"),
            (edit(1, Some(false)), "Wants to edit a file"),
            (edit(1, None), "Wants to write a file"),
            (edit(3, None), "Wants to edit 3 files"),
            (tool(""), "Wants to use forecast"),
            (tool("weather"), "Wants to use weather · forecast"),
            (link, "linear wants you to open a link"),
            (AskBody::Unknown, "Can’t answer this here"),
        ];
        for (body, words) in said {
            assert_eq!(headline(&body), words);
        }
    }

    #[test]
    fn what_is_wrong_with_a_field_says_what_would_be_right() {
        let said = [
            (FieldProblem::Required, "Required"),
            (FieldProblem::NotWholeNumber, "Enter a whole number"),
            (FieldProblem::BelowMinimum { minimum: 1.0 }, "At least 1"),
            (FieldProblem::AboveMaximum { maximum: 2.5 }, "At most 2.5"),
            (
                FieldProblem::TooShort { min_length: 1 },
                "At least 1 character",
            ),
            (FieldProblem::TooMany { max_items: 2 }, "Pick at most 2"),
        ];
        for (wrong, words) in said {
            assert_eq!(problem(&wrong), words);
        }
    }

    #[test]
    fn an_answer_says_what_it_allows_and_where() {
        let always = |subjects: &[&str], folders: &[&str], mode: &str| ChoiceOutcome::AllowAlways {
            subjects: subjects.iter().map(|it| (*it).to_owned()).collect(),
            directories: folders.iter().map(|it| (*it).to_owned()).collect(),
            mode: mode.to_owned(),
            mode_name: String::new(),
            scope: Scope::Project,
        };
        assert_ne!(
            answer(&ChoiceOutcome::GrantForTurn),
            answer(&ChoiceOutcome::GrantForSession),
            "one lasts longer than the other"
        );
        let said = [
            (
                always(&["cargo test"], &[], ""),
                "Always allow cargo test in this project",
            ),
            (
                always(&[], &["/srv"], ""),
                "Allow access to /srv in this project",
            ),
            (always(&[], &[], "auto"), "Switch to auto"),
            (always(&[], &[], ""), "Always allow in this project"),
            (
                ChoiceOutcome::AllowNetwork { hosts: Vec::new() },
                "Allow network access",
            ),
        ];
        for (outcome, words) in said {
            assert_eq!(answer(&outcome), words);
        }
    }
}
