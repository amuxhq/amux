//! What the card beside a chat says.

use app_core::card::{Section, Urgent};
use app_core::{ChildStanding, ServerView};

pub const OPENS_PARENT: &str = "Open the agent that started it";
pub const DETACHED: &str = "This folder is at a commit, not on a branch";
pub const STOPPING: &str = "Stopping…";
pub const KEEPS_RUNNING: &str = "The agent keeps running.";

pub fn section(section: Section) -> &'static str {
    match section {
        Section::Tasks => "Tasks",
        Section::Background => "Background",
        Section::Subagents => "Subagents",
    }
}

pub fn urgent(urgent: Urgent) -> &'static str {
    match urgent {
        Urgent::Waiting => "A subagent is waiting on you",
        Urgent::Failed => "A subagent failed",
        Urgent::Server => "A tool server failed",
    }
}

/// A tool server the agent is without.
pub fn server(server: &ServerView) -> String {
    match server.needs_auth {
        true => format!("{} needs sign-in", server.name),
        false => format!("{} failed to start", server.name),
    }
}

pub fn standing(standing: Option<ChildStanding>) -> &'static str {
    match standing {
        Some(ChildStanding::Waiting) => "Waiting on you",
        Some(ChildStanding::Failed) => "Failed",
        Some(ChildStanding::Away) => "Its device is away",
        Some(ChildStanding::Offline) => "Its device is offline",
        Some(ChildStanding::Running | ChildStanding::Over) | None => "Running",
    }
}
