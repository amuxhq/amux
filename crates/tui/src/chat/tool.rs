//! What a tool beside the chat draws with.

use crate::theme::Theme;

pub(crate) const RIGHT: usize = 2;

/// "+12 −4" in the inks of a change, nothing for a side with none.
pub(crate) fn counts(
    added: u32,
    removed: u32,
    theme: Theme,
) -> Vec<(String, ratatui::style::Style)> {
    let mut runs = Vec::new();
    if added > 0 {
        runs.push((format!("+{added}"), theme.ok()));
    }
    if removed > 0 {
        let gap = if added > 0 { " " } else { "" };
        runs.push((format!("{gap}\u{2212}{removed}"), theme.error()));
    }
    runs
}
