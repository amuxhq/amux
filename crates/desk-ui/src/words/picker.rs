//! What the panel says that an agent's settings are picked from.

use app_desk::NoModels;

pub const WHAT: &str = "Model, effort, permission and mode";
pub const SEARCH: &str = "Search models";
pub const OLDER: &str = "Older models";
pub const NOTHING: &str = "Nothing to choose";
pub const NOT_OFFERED: &str = "The agent doesn’t let this be changed";

pub fn none(why: NoModels) -> &'static str {
    match why {
        NoModels::Loading => "Loading models…",
        NoModels::NoneListed => "No models listed",
        NoModels::NoneFound => "No matching models",
    }
}

pub fn signed_out(device: &str) -> String {
    match device {
        "" => "Not signed in".to_owned(),
        device => format!("Not signed in on {device}"),
    }
}
