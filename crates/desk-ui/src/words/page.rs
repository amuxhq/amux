//! What is said of a web page beside a chat.

use app_core::previews::PageProblem;

use super::capital;
use super::devices::here;

pub const ADDRESS: &str = "Port or address";
pub const NO_BACK: &str = "No page before this one";
pub const NO_FORWARD: &str = "No page after this one";
pub const NOTHING_TO_RELOAD: &str = "No page yet";
pub const LEARN_MORE: &str = "Learn more";
pub const GUIDE: &str = "https://amux.sh/docs/use/previews";

pub fn pages_of(label: &str, device: &str) -> String {
    format!("Pages of {label} on {device}")
}

/// What stands where there is no page yet, and what to do.
pub fn blank(device: &str) -> (String, String) {
    (
        format!("Open a page on {device}"),
        format!("Type a port like 5173, or an address.\nHere, localhost means {device}."),
    )
}

/// The page called an address that is the device this window is on. That is
/// where the agent is too when it `reaches`.
pub fn called(address: &str, device: &str, reaches: bool, mac: bool) -> String {
    let this = here(mac);
    match reaches {
        true => {
            format!("This page is calling {address} directly, which reaches {this}, not {device}.")
        }
        false => format!(
            "This page is calling {address} directly, which means {this}, not {device}, \
             so amux blocked it."
        ),
    }
}

pub fn mistyped(typed: &str) -> String {
    format!(
        "“{typed}” isn’t a port or an address. Type a port up to 65535, like 5173, \
         or an address like localhost:3000/admin."
    )
}

pub fn reloaded(device: &str) -> String {
    format!(
        "The connection to {device} closed while amux was in the background, \
         so the page loaded again."
    )
}

/// Why there is no page, and what is to be done about it.
pub fn problem(why: &PageProblem, device: &str, mac: bool) -> (String, String) {
    match why {
        PageProblem::NothingListening { port } => (
            format!("Nothing is running on port {port}"),
            format!(
                "Nothing on {device} is listening on localhost:{port}. \
                 Start the server there, or ask the agent to, then reload."
            ),
        ),
        PageProblem::PlanLapsed => (
            format!("{device} is reachable only through the relay"),
            format!(
                "Previews through the relay need a subscription. \
                 On the same network as {device}, they connect directly."
            ),
        ),
        PageProblem::NotTheDevice { address } => (
            format!("{address} isn’t on {device}"),
            format!("A preview reaches only {device}’s own localhost and names under .localhost."),
        ),
        PageProblem::Unreachable => (
            format!("{device} can’t be reached"),
            format!("The preview loads again once {device} is back online."),
        ),
        PageProblem::Refused { address, said } => (format!("{address} didn’t load"), capital(said)),
        PageProblem::NotLoaded { said } => ("This page didn’t load".to_owned(), capital(said)),
        PageProblem::Stopped => (
            "This page stopped".to_owned(),
            "It crashed or ran out of memory twice in a row. Reload to try it again.".to_owned(),
        ),
        PageProblem::NoProxy { said } => {
            (format!("Pages can’t open on {}", here(mac)), capital(said))
        }
    }
}
