//! The composer's box: its edges, which say whether the agent acts
//! without asking, and the model, effort and permission on its foot.

use ratatui::text::{Line, Span};

use crate::text::{self, push};
use crate::theme::Theme;

/// The characters of the composer's box.
pub(crate) struct BoxGlyphs {
    top_left: &'static str,
    top_right: &'static str,
    bottom_left: &'static str,
    bottom_right: &'static str,
    across: &'static str,
    down: &'static str,
}

pub(crate) const ROUNDED: BoxGlyphs = BoxGlyphs {
    top_left: "╭",
    top_right: "╮",
    bottom_left: "╰",
    bottom_right: "╯",
    across: "─",
    down: "│",
};

const HEAVY: BoxGlyphs = BoxGlyphs {
    top_left: "┏",
    top_right: "┓",
    bottom_left: "┗",
    bottom_right: "┛",
    across: "━",
    down: "┃",
};

/// The box for this agent: heavy when it acts without asking, because the
/// warning ink is the terminal's yellow and some schemes' yellow is pale
/// enough to pass for the ordinary edge. The shape says it in any scheme.
pub(crate) fn box_glyphs(controls: &app_core::ControlsSummary) -> &'static BoxGlyphs {
    if unguarded(controls) {
        &HEAVY
    } else {
        &ROUNDED
    }
}

/// Whether this agent acts without asking first.
fn unguarded(controls: &app_core::ControlsSummary) -> bool {
    controls
        .permission
        .as_ref()
        .is_some_and(|permission| permission.never_asks)
}

/// The composer box's top edge with `words` on it in `ink`, after a short
/// run of the edge.
pub(crate) fn marked_edge_in(
    words: &str,
    ink: ratatui::style::Style,
    edge: ratatui::style::Style,
    glyphs: &BoxGlyphs,
    width: usize,
) -> Line<'static> {
    const MARGIN: usize = 2;
    let span = width.saturating_sub(2 * MARGIN + 2);
    let mut top = Line::from(Span::raw(" ".repeat(MARGIN)));
    push(
        &mut top,
        format!("{}{} ", glyphs.top_left, glyphs.across),
        edge,
        width,
    );
    push(&mut top, words, ink, width);
    push(&mut top, " ", edge, width);
    let used = text::line_width(&top) - MARGIN - 1;
    push(
        &mut top,
        glyphs.across.repeat(span.saturating_sub(used)),
        edge,
        width,
    );
    push(&mut top, glyphs.top_right, edge, width);
    top
}

/// `body` in the composer's box at the margin, its edge in `edge`, with
/// the model, effort and mode on the bottom edge. Returns the lines, the
/// mode's columns on the last line, for clicks, and where the edge's words
/// start.
pub(crate) fn framed(
    body: Vec<Line<'static>>,
    edge: ratatui::style::Style,
    glyphs: &BoxGlyphs,
    controls: &app_core::ControlsSummary,
    width: usize,
    theme: Theme,
) -> (Vec<Line<'static>>, Option<(usize, usize)>, Option<usize>) {
    const MARGIN: usize = 2;
    let span = width.saturating_sub(2 * MARGIN + 2);
    let mut out = Vec::new();
    let mut top = Line::from(Span::raw(" ".repeat(MARGIN)));
    push(&mut top, glyphs.top_left, edge, width);
    push(&mut top, glyphs.across.repeat(span), edge, width);
    push(&mut top, glyphs.top_right, edge, width);
    out.push(top);
    for line in body {
        let mut boxed = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut boxed, format!("{} ", glyphs.down), edge, width);
        boxed.spans.extend(line.spans);
        text::pad_to(&mut boxed, width - MARGIN - 1);
        push(&mut boxed, glyphs.down, edge, width);
        out.push(boxed);
    }
    // "Opus (High) · accept edits": the model faint by its name, its
    // effort beside it, and the permission and mode, which Shift+Tab (or a
    // click) changes, in the reading ink; normal ones are left unsaid.
    let known = |fact: &Option<String>| fact.clone().filter(|fact| !fact.is_empty());
    let mut label: Vec<Span<'static>> = Vec::new();
    let effort = known(&controls.effort).map(|effort| crate::words::effort_name(&effort));
    match (known(&controls.model), effort) {
        (Some(model), Some(effort)) => {
            label.push(Span::styled(format!("{model} ({effort})"), theme.faint()))
        }
        (Some(model), None) => label.push(Span::styled(model, theme.faint())),
        (None, Some(effort)) => label.push(Span::styled(format!("({effort})"), theme.faint())),
        (None, None) => {}
    }
    let mode_words = crate::words::control_words(controls).filter(|words| !words.is_empty());
    if let Some(mode) = &mode_words {
        if !label.is_empty() {
            label.push(Span::styled(" · ", theme.faint()));
        }
        // A permission under which the agent acts without asking is the one
        // setting worth noticing at a glance.
        let unguarded = unguarded(controls);
        match mode.split_once(" · ").filter(|_| unguarded) {
            // The permission leads; a mode after it is not the risk.
            Some((permission, rest)) => {
                label.push(Span::styled(permission.to_owned(), theme.warning()));
                label.push(Span::styled(format!(" · {rest}"), theme.text()));
            }
            None if unguarded => label.push(Span::styled(mode.clone(), theme.warning())),
            None => label.push(Span::styled(mode.clone(), theme.text())),
        }
    }
    let label_width: usize = label
        .iter()
        .map(|part| text::str_width(&part.content))
        .sum();
    let mut bottom = Line::from(Span::raw(" ".repeat(MARGIN)));
    push(&mut bottom, glyphs.bottom_left, edge, width);
    let mut mode = None;
    let mut label_at = None;
    if label.is_empty() || label_width + 6 > span {
        push(&mut bottom, glyphs.across.repeat(span), edge, width);
    } else {
        let rule = span.saturating_sub(label_width + 3).max(1);
        push(&mut bottom, glyphs.across.repeat(rule), edge, width);
        push(&mut bottom, " ", edge, width);
        label_at = Some(text::line_width(&bottom));
        bottom.spans.extend(label);
        if let Some(words) = &mode_words {
            let to = text::line_width(&bottom);
            mode = Some((to - text::str_width(words), to));
        }
        push(&mut bottom, format!(" {}", glyphs.across), edge, width);
    }
    text::pad_to(&mut bottom, width - MARGIN - 1);
    push(&mut bottom, glyphs.bottom_right, edge, width);
    out.push(bottom);
    (out, mode, label_at)
}
