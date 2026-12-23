//! What is said of the agents in the list, and before one goes.

use app_core::fleet::NotDone;
use app_core::kit::Ms;
use app_core::{ExitCause, FleetCard, FleetRow, RowState, SecondLine, SettleCuts, SettleWarning};
use gui::brush::Drawing;
use gui::color::Shade;
use ui_state::{DeleteWarning, WorkspaceGoes};
use wire::{Said, Wants};

use super::first_line;
use crate::icons;
use crate::theme::*;

/// "4s", "3m", "2h", "5d": as long ago as a row has room for.
pub fn age(ms: i64) -> String {
    match ms.max(0) / 1000 {
        seconds @ 0..60 => format!("{seconds}s"),
        seconds @ 60..3_600 => format!("{}m", seconds / 60),
        seconds @ 3_600..86_400 => format!("{}h", seconds / 3_600),
        seconds => format!("{}d", seconds / 86_400),
    }
}

/// A device's name without the `.local` a Mac adds to it on its own network,
/// which tells no two apart.
pub fn device(name: &str) -> &str {
    let cut = name.len().saturating_sub(".local".len());
    match name.get(cut..) {
        Some(end) if cut > 0 && end.eq_ignore_ascii_case(".local") => &name[..cut],
        _ => name,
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
    match &*card.name {
        "" => "New agent",
        name => name,
    }
}

/// How an agent stands, as the mark at the end of its row; none for one at
/// rest with nothing new.
pub struct Status {
    pub icon: Drawing,
    pub word: &'static str,
    pub ink: Shade,
    pub needs_you: bool,
}

pub fn status(card: &FleetCard) -> Option<Status> {
    let (icon, word, ink) = match &card.state {
        RowState::NeedsYou => (icons::NEEDS_YOU, "Needs you", YOU),
        RowState::Working => (icons::WORKING, "Working", TERTIARY),
        RowState::Starting => (icons::WORKING, "Starting", TERTIARY),
        RowState::Exited(ExitCause::Failed(_)) => (icons::FAILED, "Failed", FAILURE),
        RowState::HostOffline | RowState::HostAway => (icons::OFFLINE, "Offline", TERTIARY),
        _ if card.done => (icons::DONE, "Done", TEXT),
        _ => return None,
    };
    Some(Status {
        icon,
        word,
        ink,
        needs_you: card.state == RowState::NeedsYou,
    })
}

/// The agent's own words for where it stands, under its name, and whether
/// they are a caution.
pub fn line(row: &FleetRow) -> Option<(String, bool)> {
    let card = &row.card;
    if card.close_held {
        let back = format!("Settle held · sends when {} is back", device(&card.host));
        return Some((back, true));
    }
    let said = match &row.second_line {
        SecondLine::Said(said) => wants(said, &card.provider_name),
        SecondLine::Step(step) => first_line(&step.words).to_owned(),
        SecondLine::LastSaid(said) => said.clone(),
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

fn capital(words: &str) -> String {
    let mut letters = words.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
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
/// it.
pub fn about(row: &FleetRow, now_ms: Ms) -> String {
    let card = &row.card;
    let since = age(now_ms - card.phase_since_ms);
    let place = format!("{} · {}", device(&card.host), folder(&card.folder));
    let stands = match card.state {
        RowState::Working => format!("Working for {since}"),
        _ => format!("{since} ago"),
    };
    let words = line(row).map(|(words, _)| words);
    let said = [
        Some(name(card).to_owned()),
        words,
        Some(place),
        Some(stands),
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

/// "1 subagent", "3 subagents".
pub fn count_of(count: u32, one: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {one}s"),
    }
}

/// What deleting an agent takes with it.
pub fn deleting(card: &FleetCard, warning: Option<&DeleteWarning>) -> String {
    let with = match card.descendants {
        0 => "",
        _ => ", with its subagents",
    };
    let chat = format!("Its chat is deleted on every device{with}.");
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
    let files = count_of(left.files as u32, "uncommitted file");
    format!("Its worktree is removed too, with {files}{lines}.")
}

fn branch(goes: &WorkspaceGoes) -> Option<String> {
    let branch = goes.branch.as_ref()?;
    Some(match goes.branch_commits {
        Some(0) => format!("The branch {branch} goes too, since nothing was committed to it."),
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
