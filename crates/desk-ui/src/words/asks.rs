//! What the agent asks, and the answers there are to it.

use app_core::{AskBody, AskCard, ChoiceOutcome, FieldProblem, Scope};

use super::plural;

pub const UNKNOWN: &str = "The agent is asking something this version of amux can’t read. \
                           Stop the turn to move on.";
pub const NOT_CONFIRMED: &str = "Your answer may not have arrived";
pub const NOT_ACCEPTED: &str = "Your answer wasn’t accepted";

pub fn headline(card: &AskCard) -> String {
    let said = match &card.body {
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
        AskBody::Unknown => "Can’t answer this here",
    };
    said.to_owned()
}

/// Which of those that wait this is.
pub fn position(card: &AskCard) -> Option<String> {
    (card.count > 1).then(|| format!("{} of {}", card.position, card.count))
}

fn scope(scope: &Scope) -> &str {
    match scope {
        Scope::Session => "this session",
        Scope::Project => "in this project",
        Scope::ProjectShared => "in this project, for everyone",
        Scope::User => "in every project",
        Scope::Other(other) => other,
    }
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
        ChoiceOutcome::GrantForTurn | ChoiceOutcome::GrantForSession => "Grant",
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
        ChoiceOutcome::GrantForSession => "For the whole session".to_owned(),
        other => answer(other),
    }
}

/// What is wrong with what a form's field holds.
pub fn problem(problem: &FieldProblem) -> String {
    let letters = |count: u32| plural(count as usize, "character", "characters");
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
