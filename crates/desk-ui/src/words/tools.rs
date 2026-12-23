//! What the tools beside a chat are called, and what each is for.

use app_core::{Offer, Why};
use app_desk::ToolsView;

pub const REVIEW: &str = "Review";
pub const FILES: &str = "Files";
pub const TERMINAL: &str = "Terminal";
pub const BROWSER: &str = "Browser";
pub const NEW_TAB: &str = "New Tab";
pub const CLOSE_TAB: &str = "Close Tab";

pub fn terminal_detail(open: &Offer) -> &'static str {
    match open {
        Offer::Disabled(Why::NoTerminals) => "The agent’s device runs no terminals",
        Offer::Disabled(Why::OutOfReach) => "The agent’s device can’t be reached",
        _ => "A shell in the agent’s folder",
    }
}

pub fn browser_detail(tools: &ToolsView) -> String {
    match &tools.previews {
        app_core::kit::Offer::Disabled(Why::NoPreview) => {
            "This device doesn’t show its pages".to_owned()
        }
        _ => format!("Pages running on {}", tools.device),
    }
}

/// How a command that failed ended.
pub fn exit(code: i32) -> String {
    format!("exit {code}")
}
