//! What is said of the agents in the list, and before one goes.

use app_core::fleet::{NotDone, SandboxGoes};
use app_core::kit::Ms;
use app_core::{
    ExitCause, FleetCard, FleetRow, RowState, SecondLine, SettleCuts, SettleWarning, stopped_words,
};
use gui::brush::Drawing;
use ui_state::{DeleteWarning, WorkspaceGoes};
use wire::{Said, Wants};

use crate::icons;
use crate::said::{Now, capital, count_of, device, first_line, from_when};

/// "4s", "3m", "2h", "5d": as long ago as a row has room for.
pub fn age(ms: i64) -> String {
    match ms.max(0) / 1000 {
        seconds @ 0..60 => format!("{seconds}s"),
        seconds @ 60..3_600 => format!("{}m", seconds / 60),
        seconds @ 3_600..86_400 => format!("{}h", seconds / 3_600),
        seconds => format!("{}d", seconds / 86_400),
    }
}

/// A folder with its owner's home written `~`. Homes are told by where each
/// system puts them, since the folder may be on another device.
pub fn folder(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    let below = match parts[..] {
        ["", "Users", "Shared", ..] => return path.to_owned(),
        ["", "Users" | "home", _, ref below @ ..] => below,
        ["", "root", ref below @ ..] => below,
        [drive, "Users", _, ref below @ ..] if drive.ends_with(':') => below,
        _ => return path.to_owned(),
    };
    let between = if path.contains('\\') { "\\" } else { "/" };
    let mut said = vec!["~"];
    said.extend(below.iter().filter(|part| !part.is_empty()));
    said.join(between)
}

/// An agent nobody named has no name until its device has made it.
pub fn name(card: &FleetCard) -> &str {
    called(&card.name)
}

/// The same of its name alone.
pub fn called(name: &str) -> &str {
    match name {
        "" => "New agent",
        name => name,
    }
}

/// How an agent stands, where its row has a mark for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    NeedsYou,
    Working,
    Starting,
    Failed,
    Offline,
    Done,
    /// Something is written to it and not sent.
    Draft,
}

impl Stands {
    pub fn icon(self) -> Drawing {
        match self {
            Stands::NeedsYou => icons::NEEDS_YOU,
            Stands::Working | Stands::Starting => icons::WORKING,
            Stands::Failed => icons::FAILED,
            Stands::Offline => icons::OFFLINE,
            Stands::Done => icons::DONE,
            Stands::Draft => icons::DRAFT,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Stands::NeedsYou => "Needs you",
            Stands::Working => "Working",
            Stands::Starting => "Starting",
            Stands::Failed => "Failed",
            Stands::Offline => "Offline",
            Stands::Done => "Done",
            Stands::Draft => "Unsent message",
        }
    }
}

/// How an agent stands; none for one at rest with nothing new and nothing half
/// written to it.
pub fn stands(card: &FleetCard) -> Option<Stands> {
    Some(match &card.state {
        RowState::NeedsYou => Stands::NeedsYou,
        RowState::Working => Stands::Working,
        RowState::Starting => Stands::Starting,
        RowState::Exited(ExitCause::Failed(_)) => Stands::Failed,
        RowState::HostOffline | RowState::HostAway => Stands::Offline,
        _ if card.done => Stands::Done,
        _ if card.draft => Stands::Draft,
        _ => return None,
    })
}

/// The agent's own words for where it stands, under its name, and whether
/// they are a caution.
pub fn line(row: &FleetRow, now: &Now) -> Option<(String, bool)> {
    let card = &row.card;
    if card.close_held {
        let back = format!("Settle held · sends when {} is back", device(&card.host));
        return Some((back, true));
    }
    let said = match &row.second_line {
        SecondLine::Said(said) => wants(said, &card.provider_name),
        SecondLine::Step(step) => first_line(&step.words).to_owned(),
        SecondLine::LastSaid(said) => said.clone(),
        SecondLine::Stopped {
            words,
            starts_from_ms,
        } => stopped_words(words, *starts_from_ms, |at| from_when(at, now)),
        SecondLine::Exited(ExitCause::Failed(why)) => capital(why),
        SecondLine::HostRevoked => "Unpaired by its device · pair again to reach it".to_owned(),
        SecondLine::Exited(_) | SecondLine::Blank => String::new(),
    };
    match said.is_empty() {
        false => Some((said, false)),
        // A kind this build cannot read says so.
        true if card.state == RowState::Unsupported => Some(("Unknown agent".to_owned(), false)),
        true => None,
    }
}

/// What an agent wants of the person, or what stopped it.
fn wants(said: &Said, provider: &str) -> String {
    let or = |words: &str, else_said: &str| match first_line(words) {
        "" => else_said.to_owned(),
        words => words.to_owned(),
    };
    match said {
        Said::Ask { wants, more, .. } => match more {
            0 => asked(wants),
            more => format!("{} · {more} more", asked(wants)),
        },
        Said::SignedOut => format!("Signed out of {provider}"),
        Said::UsageLimit { .. } => "Usage limit reached".to_owned(),
        Said::Failed { message } => or(message, "Its turn failed"),
        Said::Died { detail } => or(detail, "Stopped unexpectedly"),
        // Told in a notification, never on a row.
        Said::TerminalFinished { command, .. } => first_line(command).to_owned(),
        Said::SetUpProposed {
            repository,
            changes: false,
        } => format!("Wants to set up sandboxes for {repository}"),
        Said::SetUpProposed { changes: true, .. } => {
            "Wants to change how sandboxes start".to_owned()
        }
        Said::KeyWanted { key, new: true, .. } => format!("Needs {}", wire::one_key(key)),
        Said::KeyWanted {
            key,
            changes,
            command,
            ..
        } => match (&**changes, first_line(command)) {
            ("", "") => format!("Wants to use your {key}"),
            ("", command) => format!("Wants to run {command} with your {key}"),
            (site, _) => format!("Wants to change something at {site}"),
        }, // Told in a notification, never on a row.
        Said::SandboxStopped { runs_on, why } => why.words(runs_on),
    }
}

fn asked(wants: &Wants) -> String {
    let said = match wants {
        Wants::Run { command } => format!("Wants to run {}", first_line(command)),
        Wants::Change { files, .. } if *files > 1 => format!("Wants to edit {files} files"),
        Wants::Change { path, created, .. } => match created {
            Some(true) => format!("Wants to create {path}"),
            Some(false) => format!("Wants to edit {path}"),
            None => format!("Wants to write {path}"),
        },
        Wants::Use { server, tool } if server.is_empty() => format!("Wants to use {tool}"),
        Wants::Use { server, tool } => format!("Wants to use {server} {tool}"),
        Wants::Question { text } => first_line(text).to_owned(),
        Wants::Plan { title } if title.is_empty() => "Has a plan for you to decide".to_owned(),
        Wants::Plan { title } => format!("Has a plan for you to decide: {}", first_line(title)),
        Wants::Access { reason } => format!("Wants access: {}", first_line(reason)),
        Wants::Other { server, text } if server.is_empty() => first_line(text).to_owned(),
        Wants::Other { server, text } => format!("{server}: {}", first_line(text)),
    };
    match said.is_empty() {
        true => "Needs you".to_owned(),
        false => said,
    }
}

/// All there is to say of an agent in the list, for the pointer resting on
/// it, with the `line` under its name.
pub fn about(row: &FleetRow, line: Option<String>, now_ms: Ms) -> String {
    let card = &row.card;
    let since = age(now_ms - card.phase_since_ms);
    let place = format!("{} · {}", device(&card.host), folder(&card.folder));
    let since = match card.state {
        RowState::Working => format!("Working for {since}"),
        _ => format!("{since} ago"),
    };
    let draft = stands(card).filter(|stands| *stands == Stands::Draft);
    let said = [
        Some(name(card).to_owned()),
        line,
        draft.map(|draft| draft.word().to_owned()),
        Some(place),
        Some(since),
    ];
    said.into_iter().flatten().collect::<Vec<_>>().join("\n")
}

/// What settling an agent cuts short, and whether its chat can go on.
pub fn settling(card: &FleetCard, warning: &SettleWarning) -> String {
    let cuts = warning
        .cuts_summary
        .as_ref()
        .map(|cuts| cut(name(card), cuts));
    let goes_on = warning.resumable || warning.provider_subagent;
    let after = match goes_on {
        true => "Its chat and edits stay, and a message resumes it.".to_owned(),
        false => format!(
            "{} can’t reopen this conversation, so settling ends it for good.",
            card.provider_name
        ),
    };
    let said = [cuts, Some("Settling stops it now.".to_owned()), Some(after)];
    said.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

fn cut(name: &str, cuts: &SettleCuts) -> String {
    let jobs = |count: u32| count_of(count, "background job");
    let subagents = |count: u32| count_of(count, "subagent");
    let (turn, has) = match *cuts {
        SettleCuts::Working => ("is working", vec![]),
        SettleCuts::WorkingAndJobs { jobs: n } => ("is working", vec![jobs(n)]),
        SettleCuts::WorkingAndSubagents { subagents: n } => ("is working", vec![subagents(n)]),
        SettleCuts::WorkingAndBoth {
            jobs: a,
            subagents: b,
        } => ("is working", vec![jobs(a), subagents(b)]),
        SettleCuts::NeedsYou => ("needs you mid-turn", vec![]),
        SettleCuts::NeedsYouAndJobs { jobs: n } => ("needs you mid-turn", vec![jobs(n)]),
        SettleCuts::NeedsYouAndSubagents { subagents: n } => {
            ("needs you mid-turn", vec![subagents(n)])
        }
        SettleCuts::NeedsYouAndBoth {
            jobs: a,
            subagents: b,
        } => ("needs you mid-turn", vec![jobs(a), subagents(b)]),
        SettleCuts::Jobs { jobs: n } => ("", vec![jobs(n)]),
        SettleCuts::Subagents { subagents: n } => ("", vec![subagents(n)]),
        SettleCuts::JobsAndSubagents {
            jobs: a,
            subagents: b,
        } => ("", vec![jobs(a), subagents(b)]),
    };
    match (turn, has.join(" and ")) {
        (turn, has) if has.is_empty() => format!("{name} {turn}."),
        ("", has) => format!("{name} has {has}."),
        (turn, has) => format!("{name} {turn} and has {has}."),
    }
}

/// What deleting an agent takes with it.
pub fn deleting(
    card: &FleetCard,
    warning: Option<&DeleteWarning>,
    sandbox: Option<&SandboxGoes>,
) -> String {
    let with = match card.descendants {
        0 => "",
        _ => ", with its subagents",
    };
    let chat = format!("Its chat is deleted on every device{with}.");
    if let Some(goes) = sandbox {
        let chat = format!("Its chat and its sandbox are deleted on every device{with}.");
        return format!("{chat} {}", goes.words);
    }
    let disk = match warning {
        None => "Its edits stay.".to_owned(),
        Some(DeleteWarning::Checking) => "Checking whether its worktree is removed too…".to_owned(),
        Some(DeleteWarning::Unknown) => "Its worktree couldn’t be checked. If it’s removed too, \
             it stays on disk while it has uncommitted changes."
            .to_owned(),
        Some(DeleteWarning::Goes(goes)) => match branch(goes) {
            Some(branch) => format!("{} {branch}", worktree(goes)),
            None => worktree(goes),
        },
    };
    format!("{chat} {disk}")
}

fn worktree(goes: &WorkspaceGoes) -> String {
    let Some(left) = &goes.uncommitted else {
        return "Its worktree is removed too.".to_owned();
    };
    // A picture or a file's mode changes with no line counted.
    let lines = [('+', left.added), ('−', left.removed)];
    let lines = lines.into_iter().filter(|(_, count)| *count > 0);
    let lines: Vec<String> = lines
        .map(|(sign, count)| format!("{sign}{count}"))
        .collect();
    let lines = match lines.is_empty() {
        true => String::new(),
        false => format!(" ({})", lines.join(" ")),
    };
    let files = count_of(left.files, "uncommitted file");
    format!("Its worktree is removed too, with {files}{lines}.")
}

fn branch(goes: &WorkspaceGoes) -> Option<String> {
    let branch = goes.branch.as_ref()?;
    Some(match goes.branch_commits {
        Some(0) => {
            format!("The branch {branch} is deleted too, since nothing was committed to it.")
        }
        Some(1) => format!("The branch {branch} keeps its 1 commit."),
        Some(commits) => format!("The branch {branch} keeps its {commits} commits."),
        None => format!("The branch {branch} stays if anything was committed to it."),
    })
}

/// Why an agent has the name it had.
pub fn not_renamed(why: &NotDone) -> String {
    match why {
        NotDone::Unreachable => "Its device can’t be reached.".to_owned(),
        NotDone::NotCarried(why) | NotDone::Unpaired(why) | NotDone::Refused(why) => why.clone(),
        NotDone::MayHaveBeen => "No answer came, so it may have been renamed.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_said_from_its_owners_home_on_every_system() {
        for (path, said) in [
            ("/Users/ada/source/amux", "~/source/amux"),
            ("/home/ada", "~"),
            ("/root/x", "~/x"),
            (r"C:\Users\ada\amux", r"~\amux"),
            ("/Users/Shared/amux", "/Users/Shared/amux"),
            ("/srv/amux", "/srv/amux"),
        ] {
            assert_eq!(folder(path), said);
        }
        assert_eq!(device("studio.local"), "studio");
        assert_eq!(device(".local"), ".local");
    }
}
