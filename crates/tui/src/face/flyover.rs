//! The settings flyover as the terminal draws it: a short list in a
//! hairline border over the box being written in, its setting's name on
//! the top edge, each choice numbered for the key that picks it.

use app_core::Reach;
use app_term::{Choice, Flyover, Setting, TermIntent, What};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

use super::{Click, Face};
use crate::text::{self, push};
use crate::theme::Theme;

/// The most choices shown at once; the list moves to keep the walked one
/// in sight.
const SHOWN: usize = 8;
/// The narrowest a flyover is, so its title and a short choice both fit.
const NARROWEST: usize = 24;

/// A flyover drawn: its lines, the click each line is, and the caret's
/// (column, line) when its field has the keys.
pub(super) struct Drawn {
    pub(super) lines: Vec<Line<'static>>,
    pub(super) clicks: Vec<Option<Click>>,
    pub(super) caret: Option<(usize, usize)>,
}

fn title(flyover: &Flyover) -> &'static str {
    let has = |mode: bool| {
        flyover
            .choices
            .iter()
            .any(|choice| matches!(choice.what, What::Mode(_)) == mode)
    };
    match flyover.of {
        Setting::Name => "Name",
        Setting::Agent => "Agent",
        Setting::Model => "Model",
        Setting::Effort => "Effort",
        Setting::Controls if has(true) && has(false) => "Permission and mode",
        Setting::Controls if has(true) => "Mode",
        Setting::Controls => "Permission",
        Setting::Place => "Runs in",
        Setting::Folder => "Folder",
        Setting::Device => "Device",
        Setting::Repository => "Repository",
        Setting::StartFrom => "Starts from",
    }
}

/// A choice's words, and what is said faintly after it, and whether that
/// is a warning.
fn words(choice: &Choice) -> (String, String, bool) {
    match &choice.what {
        What::Device { name, reach } => {
            let detail = match reach {
                Reach::Online(_) => "",
                Reach::Away => "away",
                Reach::Offline(_) => "offline",
            };
            (name.clone(), detail.to_owned(), false)
        }
        What::Agent { name, signed_out } => {
            let detail = match signed_out.as_deref().map(str::trim) {
                None => String::new(),
                Some("") => "not signed in".to_owned(),
                Some(hint) => format!("not signed in · {hint}"),
            };
            (name.clone(), detail, signed_out.is_some())
        }
        What::Model(model) => {
            let detail = [
                model.older.then_some("older"),
                Some(model.description.as_str()),
            ];
            let detail: Vec<&str> = detail
                .into_iter()
                .flatten()
                .filter(|part| !part.is_empty())
                .collect();
            (model.display_name.clone(), detail.join(" · "), false)
        }
        What::Effort(effort) => (
            crate::words::effort_name(&effort.value),
            String::new(),
            false,
        ),
        What::Permission(permission) => {
            let detail = if permission.never_asks {
                "acts without asking"
            } else if !permission.settable && !permission.unlisted {
                "not with this model"
            } else {
                ""
            };
            let words = crate::words::permission_words(permission);
            (words, detail.to_owned(), permission.never_asks)
        }
        What::Mode(mode) => (crate::words::mode_words(mode), String::new(), false),
        What::Folder(folder) => (folder.shown.clone(), String::new(), false),
        What::Named { name, detail } | What::PullRequest { name, detail } => {
            (name.clone(), detail.clone(), false)
        }
        What::Under { name, detail, .. } => (name.clone(), detail.clone(), false),
    }
}

/// The flyover in its border, at most `room` columns wide.
pub(super) fn draw(face: &Face, flyover: &Flyover, room: usize, theme: Theme) -> Drawn {
    let wide = usize::MAX / 4;
    let mut rows: Vec<Line<'static>> = Vec::new();
    let mut clicks: Vec<Option<Click>> = Vec::new();
    let mut caret = None;
    if let Some(id) = &flyover.field {
        let mut line = Line::from(Span::styled("› ", theme.muted()));
        let at = text::line_width(&line);
        let editor = face.editor(id);
        match editor.filter(|editor| !editor.is_empty()) {
            Some(editor) => {
                caret = Some((at + editor.cursor_chars(), 0));
                push(&mut line, editor.text(), theme.text(), wide);
            }
            None => {
                caret = Some((at, 0));
                let hint = match flyover.of {
                    Setting::Name => "named automatically",
                    Setting::Repository => "name, or owner/name",
                    Setting::StartFrom => "a branch, or a pull request’s number",
                    _ => "type a path or a name",
                };
                push(&mut line, hint, theme.faint(), wide);
            }
        }
        rows.push(line);
        clicks.push(None);
        if flyover.of == Setting::Name
            && let Some(problem) = face
                .screen
                .pages
                .new_agent
                .as_ref()
                .and_then(|page| page.name_problem)
        {
            let mut why = Line::from(Span::raw("  "));
            push(
                &mut why,
                crate::words::name_problem(problem),
                theme.warning(),
                wide,
            );
            rows.push(why);
            clicks.push(None);
        }
    }
    if let Some(filter) = &flyover.filter {
        let mut line = Line::from(Span::styled("  ", theme.muted()));
        match filter.is_empty() {
            true => push(&mut line, "type to filter", theme.faint(), wide),
            false => push(&mut line, filter, theme.text(), wide),
        }
        rows.push(line);
        clicks.push(None);
    }
    let numbered = flyover.filter.is_none() && flyover.field.is_none();
    let headed = title(flyover) == "Permission and mode";
    let walk = flyover.walk;
    let from = walk.unwrap_or(0).saturating_sub(SHOWN - 1);
    for (at, choice) in flyover.choices.iter().enumerate().skip(from).take(SHOWN) {
        let pull = |choice: &Choice| matches!(choice.what, What::PullRequest { .. });
        if pull(choice) && (at == from || !pull(&flyover.choices[at - 1])) {
            let mut line = Line::from(Span::raw("  "));
            let ink = theme.muted().add_modifier(Modifier::BOLD);
            push(&mut line, "Carry on with a pull request", ink, wide);
            rows.push(line);
            clicks.push(None);
        }
        if let What::Under {
            over: Some(over), ..
        } = &choice.what
        {
            let mut line = Line::from(Span::raw("  "));
            let ink = theme.muted().add_modifier(Modifier::BOLD);
            push(&mut line, over, ink, wide);
            rows.push(line);
            clicks.push(None);
        }
        if headed {
            let first_of = |mode: bool| {
                let kind = |choice: &Choice| matches!(choice.what, What::Mode(_)) == mode;
                kind(choice) && (at == 0 || !kind(&flyover.choices[at - 1]))
            };
            let heading = match (first_of(false), first_of(true)) {
                (true, _) => Some("Permission"),
                (_, true) => Some("Mode"),
                _ => None,
            };
            if let Some(heading) = heading {
                let mut line = Line::from(Span::raw("  "));
                push(
                    &mut line,
                    heading,
                    theme.muted().add_modifier(Modifier::BOLD),
                    wide,
                );
                rows.push(line);
                clicks.push(None);
            }
        }
        let picks = choice.pick.ready().is_some();
        let lit = walk == Some(at) && picks;
        let mut row = Line::from(Span::styled(
            if lit { "› " } else { "  " },
            theme.attention(),
        ));
        if numbered {
            push(&mut row, format!("{}. ", at + 1), theme.muted(), wide);
        }
        let (label, detail, caution) = words(choice);
        let ink = match (picks, lit) {
            (false, _) => theme.faint(),
            (true, true) => theme.bright(),
            (true, false) => theme.text(),
        };
        push(&mut row, label, ink, wide);
        // The mark before the detail, so a long detail cut at the edge
        // never takes it.
        if choice.current {
            push(&mut row, " ✓", theme.faint(), wide);
        }
        if !detail.is_empty() {
            let ink = if caution {
                theme.warning()
            } else {
                theme.faint()
            };
            push(&mut row, format!(" · {detail}"), ink, wide);
        }
        rows.push(row);
        clicks.push(match choice.pick.ready() {
            Some(TermIntent::Act(act)) => Some(Click::Do(TermIntent::Act(act.clone()))),
            _ => None,
        });
    }
    let quiet = flyover.looking.clone();
    for said in quiet.into_iter().chain(flyover.said.clone()) {
        for part in text::wrap(&said, room.saturating_sub(8).clamp(8, 60)) {
            let mut line = Line::from(Span::raw("  "));
            push(&mut line, part, theme.faint(), wide);
            rows.push(line);
            clicks.push(None);
        }
    }
    if flyover.choices.is_empty() && flyover.of != Setting::Name && flyover.looking.is_none() {
        let mut none = Line::from(Span::raw("  "));
        push(&mut none, "nothing matches", theme.faint(), wide);
        rows.push(none);
        clicks.push(None);
    }
    let heading = title(flyover);
    let inner = crate::panel::content_width(&rows)
        .max(text::str_width(heading) + 3)
        .max(NARROWEST)
        .min(room.saturating_sub(4).max(8));
    let lines = crate::panel::bordered(heading, rows, inner, &[], None, theme);
    let clicks = std::iter::once(None).chain(clicks).chain([None]).collect();
    Drawn {
        lines,
        clicks,
        caret: caret.map(|(col, line): (usize, usize)| ((col + 2).min(inner + 1), line + 1)),
    }
}
