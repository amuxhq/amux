//! What the page a new agent is started from says, and the chooser of its
//! folder.

use app_core::Why;
use app_core::new_agent::{FolderGroupOf, FoldersView, NewAgentView, Offered, WhyNot};

use crate::said::{self, capital};
use crate::{files, writing};

pub const HEADING: &str = "What should we build";

/// What the heading names: the repository its sandbox is of, or the folder.
pub fn built_in(page: &NewAgentView) -> Option<&str> {
    match &page.sandbox {
        Some(sandbox) => sandbox.repository.as_deref(),
        None => page.folder.as_ref().map(|folder| &*folder.name),
    }
}
pub const PROMPT: &str = "Ask anything";
pub const CHOOSE: &str = "Choose a folder";
pub const LOADING: &str = "Loading…";
pub const RUNS_ON: &str = "Agent, model and effort";
pub const WORKSPACE: &str = "New workspace";
pub const EVERYWHERE: &str = "All devices";
pub const KEEP: &str = "Keep in Repositories";
pub const LET_GO: &str = "Remove from Repositories";
pub const REMOVE: &str = "Remove from Recent";

/// What the workspace's switch means as it stands.
pub fn workspace(on: bool) -> &'static str {
    match on {
        true => {
            "The agent gets a new workspace: a git worktree on a new branch, so your checkout \
             stays as it is"
        }
        false => "The agent works in the folder itself",
    }
}

/// The device it is to run on, as a sentence has it.
pub fn device(page: &NewAgentView, here: &str) -> Option<String> {
    let chosen = page.devices.iter().find(|device| device.chosen)?;
    Some(match chosen.here {
        true => here.to_owned(),
        false => said::device(&chosen.name).to_owned(),
    })
}

/// What came of the last thing asked for here, which can be put away.
pub fn said_once(page: &NewAgentView, device: Option<&str>) -> Vec<String> {
    let unattached = page.unattached.as_ref().map(writing::not_attached);
    let gave_way = page
        .gave_way
        .as_ref()
        .map(|agent| format!("{agent} isn’t offered there any more, so another agent is chosen."));
    let folder = page.folder_not_changed.as_ref();
    let folder = folder.map(|why| format!("The folder wasn’t changed: {}", why_not(why, device)));
    [unattached, gave_way, folder]
        .into_iter()
        .flatten()
        .collect()
}

/// What is so for as long as the page stands as it does. Code is between
/// backticks.
pub fn stands(page: &NewAgentView, device: Option<&str>) -> Vec<String> {
    let waiting = match page.waiting {
        0 => None,
        1 => Some("1 more agent that wasn’t started waits to come back here.".to_owned()),
        more => Some(format!(
            "{more} more agents that weren’t started wait to come back here."
        )),
    };
    let start = match &page.start {
        app_core::kit::Offer::Disabled(why) => unstartable(why, device.unwrap_or("the device")),
        _ => None,
    };
    let gone = page
        .device_gone
        .then(|| "The device it was to run on is no longer paired. Choose another.".to_owned());
    let agent = page.agents.iter().find(|agent| agent.chosen);
    let agent = agent.zip(device).and_then(|(agent, device)| {
        let name = &agent.name;
        match &agent.signed_out {
            Some(hint) => {
                let steps = match hint.trim().trim_end_matches('.') {
                    "" => "Sign it in there.".to_owned(),
                    steps => format!("{steps} there."),
                };
                Some(format!("{name} isn’t signed in on {device}. {steps}"))
            }
            None if agent.offered == Offered::Unavailable => Some(format!(
                "Couldn’t get {name}’s options from {device}. It’ll start with the defaults there."
            )),
            None => None,
        }
    });
    let name = page.name_problem;
    let name = name.map(|problem| format!("{}.", said::why_not(&Why::NotAName(problem))));
    [waiting, start, gone, agent, name]
        .into_iter()
        .flatten()
        .collect()
}

/// Why nothing can start there, where the page does not say so already.
fn unstartable(why: &Why, device: &str) -> Option<String> {
    match why {
        Why::OutOfReach => Some(format!("{} can’t be reached just now.", capital(device))),
        Why::NeedsUpdate => Some(format!(
            "amux on {device} needs updating before it can start agents."
        )),
        Why::NoAgent => Some(format!("{} offers no agent to start.", capital(device))),
        _ => None,
    }
}

fn why_not(why: &WhyNot, device: Option<&str>) -> String {
    match why {
        WhyNot::Refused(words) => words.clone(),
        WhyNot::OutOfReach(name) => {
            let device = name.as_deref().or(device).unwrap_or("the device");
            format!("{} can’t be reached.", capital(device))
        }
        WhyNot::Lost => "No answer came, so it may or may not have happened.".to_owned(),
        WhyNot::NotKnown => "It isn’t known whether it happened.".to_owned(),
    }
}

/// What the chooser's field asks for.
pub fn search(view: &FoldersView) -> &'static str {
    match view.places.len() > 1 {
        true => "Search every device, or type a path",
        false => "Search folders, or type a path",
    }
}

/// What stands over some of the folders.
pub fn group(of: &FolderGroupOf, view: &FoldersView) -> Option<String> {
    let said = match of {
        FolderGroupOf::LatelyEverywhere => "Recent on all devices",
        FolderGroupOf::Kept => "Repositories",
        FolderGroupOf::Lately => "Recent",
        FolderGroupOf::Found(device) => {
            let mut places = view.places.iter();
            let place = places.find(|place| place.device.as_ref() == Some(device))?;
            return Some(said::device(&place.name).to_owned());
        }
        FolderGroupOf::Inside => return None,
    };
    Some(said.to_owned())
}

/// Why no folder is listed.
pub fn none(view: &FoldersView, device: &str) -> Option<String> {
    if let Some(why) = &view.problem {
        return Some(files::problem(why, device, true));
    }
    if let Some(path) = &view.missing {
        return Some(format!("{} has no folder called {path}.", capital(device)));
    }
    if view.groups.iter().any(|group| !group.rows.is_empty()) {
        return None;
    }
    let said = match () {
        () if view.loading => files::LOADING,
        () if view.inside.is_some() => "No folders here.",
        () if !view.words.words.text.is_empty() => {
            "No folder you’ve used matches. Type its path, or browse."
        }
        () => return None,
    };
    Some(said.to_owned())
}

pub fn browse(device: &str) -> String {
    format!("Browse {device}…")
}

/// "Use “scratch”": takes the folder looked in.
pub fn take(folder: &str) -> String {
    let folder = if folder == "~" { "Home" } else { folder };
    format!("Use “{folder}”")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn why_nothing_can_start_begins_as_a_sentence_and_is_said_once() {
        let said = |why| unstartable(&why, "this Mac");
        let away = said(Why::OutOfReach);
        assert_eq!(away.as_deref(), Some("This Mac can’t be reached just now."));
        assert_eq!(
            said(Why::NeedsUpdate).as_deref(),
            Some("amux on this Mac needs updating before it can start agents.")
        );
        // The button says these.
        assert_eq!(said(Why::NothingWritten), None);
        assert_eq!(said(Why::NoFolder), None);
    }

    #[test]
    fn a_folder_that_was_not_changed_names_the_device_that_was_asked() {
        let away = |name: Option<&str>| WhyNot::OutOfReach(name.map(str::to_owned));
        let said = |why, device| why_not(&why, device);
        assert_eq!(said(away(Some("studio")), None), "Studio can’t be reached.");
        assert_eq!(
            said(away(None), Some("this PC")),
            "This PC can’t be reached."
        );
        assert_eq!(said(away(None), None), "The device can’t be reached.");
        assert_eq!(take("~"), "Use “Home”");
    }
}
