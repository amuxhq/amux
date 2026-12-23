//! What a terminal says of how it stands.

use app_core::terminals::{EndAsk, PasteAsk, TerminalProblem, TerminalsDid, TerminalsProblem};

pub const UNSENT: &str = "What you typed wasn’t sent";
pub const RECONNECTING: &str = "Reconnecting…";
pub const SHARED: &str = "Open on another device too";
pub const PASTE_DETAIL: &str = "Each line runs as a command as soon as it is pasted.";

pub fn problem(why: &TerminalProblem) -> String {
    match why {
        TerminalProblem::Unreachable => "The device couldn’t be reached in time.",
        TerminalProblem::NotOffered => "This device doesn’t run terminals.",
        TerminalProblem::Ended => "The device no longer has this terminal.",
        TerminalProblem::Unreadable => "Not all of it could be read in time.",
        TerminalProblem::Said(said) => said,
    }
    .to_owned()
}

pub fn not_done(what: &TerminalsProblem) -> String {
    let did = match what.did {
        TerminalsDid::Send => "Couldn’t send it to the chat",
        TerminalsDid::Copy => "Couldn’t copy it",
        TerminalsDid::End => "Couldn’t end the terminal",
        TerminalsDid::Rename => "Couldn’t rename the terminal",
    };
    format!("{did}: {}", problem(&what.why))
}

pub fn sized_for(device: &str) -> String {
    match device {
        "" => "Sized for another window".to_owned(),
        device => format!("Sized for {device}"),
    }
}

pub fn ended(code: Option<i32>) -> String {
    match code {
        None | Some(0) => "Ended".to_owned(),
        Some(code) => format!("Ended with exit {code}"),
    }
}

pub fn paste(ask: &PasteAsk) -> String {
    format!("Paste {} lines?", ask.lines)
}

pub fn ends(ask: &EndAsk) -> String {
    match &*ask.command {
        "" => "The command running in it stops.".to_owned(),
        command => format!("{command} is running, and stops with it."),
    }
}
